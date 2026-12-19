//! Microsoft 365 (Exchange Online) over Microsoft Graph.
//!
//! The person signs in in their browser (authorisation code with PKCE, no client secret); the
//! browser hands the code back to a listener on this computer. The tokens live only as long as the
//! connection; who wants to stay signed in has the refresh token kept in the [`Vault`](crate::Vault).
//! Apart from moving and forwarding a mail, only `GET` is sent to Graph.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{Check, Connection, Connector, Field, Help, Keep, Report, Right, TestRun, Values, Verdict};

mod help;
mod inbox;
mod loopback;
#[cfg(feature = "test-mail")]
mod testmail;
#[cfg(feature = "test-mail")]
pub use testmail::TestMail;

use help::{HELP, PRIVATE_HELP};
use loopback::{Listeners, encode};

const LOGIN: &str = "https://login.microsoftonline.com";
const GRAPH: &str = "https://graph.microsoft.com/v1.0";
/// What the test asks for: reading, and the right to send, so that it can tell whether that one is
/// there. The test itself only reads.
const SCOPES: &str = "openid profile offline_access User.Read Mail.Read.Shared Mail.Send Mail.Send.Shared";
/// A private account has no shared mailboxes: it reads its own.
const PERSONAL_SCOPES: &str = "openid profile offline_access User.Read Mail.Read Mail.Send";
/// Stands in the sign-in address for the directory of private accounts (outlook.com, hotmail).
const PERSONAL: &str = "consumers";
/// What opening asks for: moving and sending mails. Sending from the own mailbox needs `Mail.Send`,
/// from a shared one `Mail.Send.Shared`.
const OPEN_SCOPES: &str = "openid profile offline_access User.Read Mail.ReadWrite.Shared Mail.Send Mail.Send.Shared";
const PERSONAL_OPEN_SCOPES: &str = "openid profile offline_access User.Read Mail.ReadWrite Mail.Send";

const FIELDS: [Field; 3] = [
    Field {
        key: "client",
        label: "Anwendungs-ID (Client)",
        hint: "00000000-0000-0000-0000-000000000000",
    },
    Field {
        key: "tenant",
        label: "Verzeichnis-ID (Mandant)",
        hint: "00000000-0000-0000-0000-000000000000",
    },
    Field {
        key: "mailbox",
        label: "Postfach",
        hint: "rechnung@firma.de",
    },
];

const RIGHTS: [Right; 11] = [
    Right {
        name: "User.Read",
        purpose: "Anmelden und eigenes Profil lesen",
    },
    Right {
        name: "openid",
        purpose: "Stellt fest, wer sich anmeldet",
    },
    Right {
        name: "profile",
        purpose: "Name und Benutzername lesen",
    },
    Right {
        name: "offline_access",
        purpose: "Angemeldet bleiben, ohne neue Anmeldung",
    },
    Right {
        name: "Mail.Read.Shared",
        purpose: "Eigene und freigegebene Mails lesen",
    },
    Right {
        name: "Mail.ReadWrite.Shared",
        purpose: "Eigene und freigegebene Mails verschieben",
    },
    Right {
        name: "email",
        purpose: "E-Mail-Adresse des Benutzers lesen",
    },
    Right {
        name: "Mail.Read",
        purpose: "Eigene Mails lesen",
    },
    Right {
        name: "Mail.ReadWrite",
        purpose: "Eigene Mails verschieben",
    },
    Right {
        name: "Mail.Send",
        purpose: "Mails im eigenen Namen senden",
    },
    Right {
        name: "Mail.Send.Shared",
        purpose: "Mails im Namen anderer Postfächer senden",
    },
];

const PRIVATE_FIELDS: [Field; 1] = [Field {
    key: "client",
    label: "Anwendungs-ID (Client)",
    hint: "00000000-0000-0000-0000-000000000000",
}];

const PRIVATE_RIGHTS: [Right; 7] = [
    Right {
        name: "User.Read",
        purpose: "Anmelden und eigenes Profil lesen",
    },
    Right {
        name: "openid",
        purpose: "Stellt fest, wer sich anmeldet",
    },
    Right {
        name: "profile",
        purpose: "Name und Benutzername lesen",
    },
    Right {
        name: "offline_access",
        purpose: "Angemeldet bleiben, ohne neue Anmeldung",
    },
    Right {
        name: "Mail.Read",
        purpose: "Eigene Mails lesen",
    },
    Right {
        name: "Mail.ReadWrite",
        purpose: "Eigene Mails verschieben",
    },
    Right {
        name: "Mail.Send",
        purpose: "Weiterleitungen senden",
    },
];

/// Status and body of an answer.
type Answer = Result<(u16, String), String>;

/// The requests the connector makes. A trait so tests run without a network.
pub trait Web: Send + Sync {
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Answer;
    fn get(&self, url: &str, token: &str) -> Answer;
    /// Like `get`, for a body that is not text: a whole mail.
    fn get_bytes(&self, url: &str, token: &str) -> Result<(u16, Vec<u8>), String>;
    fn post_json(&self, url: &str, token: &str, body: &str) -> Result<(u16, Vec<u8>), String>;
    fn patch_json(&self, url: &str, token: &str, body: &str) -> Result<(u16, Vec<u8>), String>;
}

/// Ids that stay when a mail is moved: tags and log hang on them.
const PREFER: &str = "IdType=\"ImmutableId\"";
/// The largest mail that is fetched, attachments included.
const MAX_MAIL: u64 = 60 * 1024 * 1024;

/// [`Web`] over `ureq`. Redirects are not followed, so the token goes only where it was sent.
struct UreqWeb(ureq::Agent);

impl UreqWeb {
    fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .build();
        Self(config.into())
    }

    fn answer(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Answer {
        let mut response = result.map_err(|e| format!("Keine Verbindung: {e}"))?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Antwort nicht lesbar: {e}"))?;
        Ok((status, body))
    }
}

impl UreqWeb {
    fn send_json(
        call: ureq::RequestBuilder<ureq::typestate::WithBody>,
        token: &str,
        body: &str,
    ) -> Result<(u16, Vec<u8>), String> {
        let bearer = format!("Bearer {token}");
        let call = call
            .header("Authorization", &bearer)
            .header("Prefer", PREFER)
            .header("Content-Type", "application/json");
        let mut response = call.send(body).map_err(|e| format!("Keine Verbindung: {e}"))?;
        let status = response.status().as_u16();
        let answer = response.body_mut().with_config().limit(MAX_MAIL).read_to_vec();
        Ok((status, answer.map_err(|e| format!("Antwort nicht lesbar: {e}"))?))
    }
}

impl Web for UreqWeb {
    fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Answer {
        Self::answer(self.0.post(url).send_form(form.iter().copied()))
    }

    fn get(&self, url: &str, token: &str) -> Answer {
        let bearer = format!("Bearer {token}");
        Self::answer(
            self.0
                .get(url)
                .header("Authorization", &bearer)
                .header("Prefer", PREFER)
                .call(),
        )
    }

    fn post_json(&self, url: &str, token: &str, body: &str) -> Result<(u16, Vec<u8>), String> {
        Self::send_json(self.0.post(url), token, body)
    }

    fn patch_json(&self, url: &str, token: &str, body: &str) -> Result<(u16, Vec<u8>), String> {
        Self::send_json(self.0.patch(url), token, body)
    }

    fn get_bytes(&self, url: &str, token: &str) -> Result<(u16, Vec<u8>), String> {
        let bearer = format!("Bearer {token}");
        let call = self
            .0
            .get(url)
            .header("Authorization", &bearer)
            .header("Prefer", PREFER);
        let mut response = call.call().map_err(|e| format!("Keine Verbindung: {e}"))?;
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MAX_MAIL).read_to_vec();
        Ok((status, body.map_err(|e| format!("Antwort nicht lesbar: {e}"))?))
    }
}

/// The filled-in values, checked.
struct Account<'a> {
    tenant: &'a str,
    client: &'a str,
    mailbox: &'a str,
}

impl<'a> Account<'a> {
    fn read(values: &'a Values, private: bool) -> Result<Self, String> {
        let value = |key: &str| values.get(key).map_or("", |v| v.trim());
        let account = Self {
            tenant: if private { PERSONAL } else { value("tenant") },
            client: value("client"),
            mailbox: if private { "" } else { value("mailbox") },
        };
        if !is_guid(account.client) {
            return Err(format!("{}: erwartet wird {}", FIELDS[0].label, FIELDS[0].hint));
        }
        // A private account reads its own mailbox: the address only picks the account to sign in.
        if account.personal() {
            return Ok(account);
        }
        if !is_guid(account.tenant) {
            return Err(format!("{}: erwartet wird {}", FIELDS[1].label, FIELDS[1].hint));
        }
        let parts: Vec<&str> = account.mailbox.split('@').collect();
        if parts.len() != 2 || parts.iter().any(|p| p.is_empty()) || account.mailbox.contains(char::is_whitespace) {
            return Err(format!("{}: keine E-Mail-Adresse", FIELDS[2].label));
        }
        Ok(account)
    }
}

impl Account<'_> {
    fn personal(&self) -> bool {
        self.tenant == PERSONAL
    }

    fn scopes(&self) -> &'static str {
        if self.personal() { PERSONAL_SCOPES } else { SCOPES }
    }

    /// What a kept sign-in belongs to: changed values need a new one.
    fn fingerprint(&self) -> String {
        format!("{}|{}|{}", self.tenant, self.client, self.mailbox)
    }

    fn open_scopes(&self) -> &'static str {
        if self.personal() {
            PERSONAL_OPEN_SCOPES
        } else {
            OPEN_SCOPES
        }
    }

    /// Where Graph has the mailbox.
    fn root(&self) -> String {
        if self.personal() {
            format!("{GRAPH}/me")
        } else {
            format!("{GRAPH}/users/{}", encode(self.mailbox))
        }
    }
}

fn is_guid(text: &str) -> bool {
    text.len() == 36
        && text.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// What the token endpoint gave.
struct Token {
    access: String,
    /// The granted rights, without the address of Graph in front.
    scopes: Vec<String>,
    /// An id token came with it: `openid` works.
    identity: bool,
    /// Gets a new access token; there when `offline_access` works. Kept in memory only.
    refresh: Option<String>,
}

impl Token {
    fn read(json: &Value) -> Option<Self> {
        let scopes = json["scope"].as_str().unwrap_or_default();
        Some(Self {
            access: json["access_token"].as_str()?.to_string(),
            scopes: scopes
                .split_whitespace()
                .map(|s| s.rsplit('/').next().unwrap_or(s).to_string())
                .collect(),
            identity: json["id_token"].is_string(),
            refresh: json["refresh_token"].as_str().map(str::to_string),
        })
    }

    fn has(&self, right: &str) -> bool {
        self.scopes.iter().any(|s| s.eq_ignore_ascii_case(right))
    }
}

/// Status (0 without an answer) and what went wrong.
type Failure = (u16, String);

/// Company accounts and private ones differ in what is asked for; each is a tab of its own.
pub struct Microsoft {
    web: Arc<dyn Web>,
    private: bool,
}

impl Microsoft {
    pub fn new() -> Self {
        Self::with_web(Arc::new(UreqWeb::new()))
    }

    pub fn with_web(web: Arc<dyn Web>) -> Self {
        Self { web, private: false }
    }

    /// For private accounts (outlook.com, hotmail).
    pub fn private() -> Self {
        Self::new().for_private()
    }

    pub fn for_private(mut self) -> Self {
        self.private = true;
        self
    }

    fn sign_in(&self, account: &Account, scopes: &str, run: &TestRun) -> Result<Token, String> {
        let listeners = Listeners::open()?;
        let redirect = format!("http://localhost:{}", listeners.port);
        let verifier = random_text()?;
        let state = random_text()?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let query = [
            ("client_id", account.client),
            ("response_type", "code"),
            ("redirect_uri", &redirect),
            ("response_mode", "query"),
            ("scope", scopes),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("prompt", "select_account"),
        ]
        .map(|(key, value)| format!("{key}={}", encode(value)))
        .join("&");
        (run.open_browser)(&format!("{LOGIN}/{}/oauth2/v2.0/authorize?{query}", account.tenant));
        let code = listeners.wait_for_code(&state, run)?;

        let url = format!("{LOGIN}/{}/oauth2/v2.0/token", account.tenant);
        let (status, body) = self.web.post_form(
            &url,
            &[
                ("client_id", account.client),
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &redirect),
                ("code_verifier", &verifier),
                ("scope", scopes),
            ],
        )?;
        let json: Value = serde_json::from_str(&body).unwrap_or_default();
        Token::read(&json)
            .filter(|_| status == 200)
            .ok_or_else(|| sign_in_error(json["error_description"].as_str().unwrap_or("kein Token erhalten")))
    }

    /// Signs in with a kept refresh token, without the browser. `None` when there is none for
    /// these values or Microsoft does not take it any more.
    fn kept(&self, account: &Account, keep: Option<&Keep>) -> Result<Option<Token>, String> {
        let Some(secret) = keep.and_then(|k| k.vault.load(&k.id)) else {
            return Ok(None);
        };
        let Some((of, refresh)) = secret.split_once('\n') else {
            return Ok(None);
        };
        if of != account.fingerprint() {
            return Ok(None);
        }
        let scopes = account.open_scopes();
        let answer = refreshed(self.web.as_ref(), account.tenant, account.client, scopes, refresh)?;
        Ok(answer.ok())
    }

    fn read(&self, url: &str, token: &Token) -> Result<Value, Failure> {
        let (status, body) = self.web.get(url, &token.access).map_err(|e| (0, e))?;
        let json: Value = serde_json::from_str(&body).map_err(|_| (status, format!("HTTP {status}")))?;
        if status == 200 {
            return Ok(json);
        }
        let code = json["error"]["code"].as_str().unwrap_or("unbekannt");
        Err((status, format!("HTTP {status}: {code}")))
    }

    /// Looks at the inbox and reads the id of one mail: no subject, no text.
    fn read_inbox(&self, root: &str, token: &Token) -> Result<(), Failure> {
        let inbox = format!("{root}/mailFolders/inbox");
        self.read(&format!("{inbox}?$select=id"), token)?;
        self.read(&format!("{inbox}/messages?$top=1&$select=id"), token)?;
        Ok(())
    }

    fn report(&self, account: &Account, token: &Token) -> Report {
        let me = self.read(&format!("{GRAPH}/me?$select=userPrincipalName"), token);
        let mut report = Report::default();
        let user = me.as_ref().ok().and_then(|me| me["userPrincipalName"].as_str());
        report
            .lines
            .push(format!("Angemeldet als {}", user.unwrap_or("unbekannt")));
        for right in self.rights() {
            let (verdict, note) = match right.name {
                "User.Read" => tried(me.as_ref().map(|_| ())),
                "openid" => granted(token.identity),
                // A private account does not list it, the id token shows it.
                "profile" => granted(token.has("profile") || account.personal() && token.identity),
                "offline_access" => granted(token.refresh.is_some()),
                "Mail.Read.Shared" if !account.personal() => self.check_read(account, token),
                "Mail.Read" if account.personal() => self.check_read(account, token),
                "Mail.Send" => granted(token.has(right.name)),
                "Mail.Send.Shared" if !account.personal() => granted(token.has(right.name)),
                _ => unneeded(token.has(right.name)),
            };
            report.checks.push(Check {
                right: right.name,
                verdict,
                note,
            });
        }
        report
    }

    fn check_read(&self, account: &Account, token: &Token) -> (Verdict, String) {
        let rights: &[&str] = if account.personal() {
            &["Mail.Read", "Mail.ReadWrite"]
        } else {
            &["Mail.Read.Shared", "Mail.ReadWrite.Shared"]
        };
        if !rights.iter().any(|right| token.has(right)) {
            return granted(false);
        }
        match self.read_inbox(&account.root(), token) {
            Ok(()) => ok(),
            Err((403 | 404, why)) => (
                Verdict::Failed,
                format!("Recht da, Postfach nicht erreichbar ({why}). Adresse und Vollzugriff prüfen."),
            ),
            Err((_, why)) => (Verdict::Failed, why),
        }
    }
}

/// A note is only there to say what is wrong.
fn ok() -> (Verdict, String) {
    (Verdict::Ok, String::new())
}

/// A right that is needed.
fn granted(yes: bool) -> (Verdict, String) {
    if yes {
        ok()
    } else {
        (Verdict::Failed, "Fehlt".to_string())
    }
}

/// A right that is not needed now: missing is no fault.
fn unneeded(yes: bool) -> (Verdict, String) {
    if yes { ok() } else { (Verdict::Later, String::new()) }
}

fn tried(result: Result<(), &Failure>) -> (Verdict, String) {
    match result {
        Ok(()) => ok(),
        Err((_, why)) => (Verdict::Failed, why.clone()),
    }
}

impl Default for Microsoft {
    fn default() -> Self {
        Self::new()
    }
}

impl Connector for Microsoft {
    fn id(&self) -> &'static str {
        if self.private { "microsoft_privat" } else { "microsoft" }
    }

    fn name(&self) -> &'static str {
        if self.private {
            "Microsoft Privat"
        } else {
            "Microsoft Geschäftlich"
        }
    }

    fn fields(&self) -> &'static [Field] {
        if self.private { &PRIVATE_FIELDS } else { &FIELDS }
    }

    fn rights(&self) -> &'static [Right] {
        if self.private { &PRIVATE_RIGHTS } else { &RIGHTS }
    }

    fn help(&self) -> Help {
        if self.private { PRIVATE_HELP } else { HELP }
    }

    fn test(&self, values: &Values, run: &TestRun) -> Result<Report, String> {
        let account = Account::read(values, self.private)?;
        let token = self.sign_in(&account, account.scopes(), run)?;
        Ok(self.report(&account, &token))
    }

    fn open(&self, values: &Values, run: &TestRun, keep: Option<&Keep>) -> Result<Box<dyn Connection>, String> {
        let account = Account::read(values, self.private)?;
        let token = match self.kept(&account, keep)? {
            Some(token) => token,
            None => self.sign_in(&account, account.open_scopes(), run)?,
        };
        let remark = keep.and_then(|keep| {
            let refresh = token.refresh.as_ref()?;
            let secret = format!("{}\n{refresh}", account.fingerprint());
            let stored = keep.vault.store(&keep.id, &secret);
            stored.err().map(|why| format!("Anmeldung nicht gespeichert: {why}"))
        });
        // A private account is named after who signed in.
        let name = if account.personal() {
            let me = self
                .read(&format!("{GRAPH}/me?$select=userPrincipalName"), &token)
                .map_err(|(_, why)| format!("Eigenes Konto nicht lesbar: {why}"))?;
            me["userPrincipalName"].as_str().unwrap_or("privat").to_string()
        } else {
            account.mailbox.to_string()
        };
        let mut inbox = inbox::Inbox::new(self.web.clone(), &account, name, token);
        inbox.keep(keep.cloned(), account.fingerprint(), remark);
        Ok(Box::new(inbox))
    }
}

/// A new token for a refresh token. The inner error is Microsoft's refusal, the outer one that
/// there was no answer. The old refresh token stays when no new one comes.
fn refreshed(
    web: &dyn Web,
    tenant: &str,
    client: &str,
    scopes: &str,
    refresh: &str,
) -> Result<Result<Token, String>, String> {
    let url = format!("{LOGIN}/{tenant}/oauth2/v2.0/token");
    let form = [
        ("client_id", client),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh),
        ("scope", scopes),
    ];
    let (status, body) = web.post_form(&url, &form)?;
    let json: Value = serde_json::from_str(&body).unwrap_or_default();
    Ok(match Token::read(&json).filter(|_| status == 200) {
        Some(mut token) => {
            token.refresh = token.refresh.or_else(|| Some(refresh.to_string()));
            Ok(token)
        }
        None => Err(sign_in_error(
            json["error_description"].as_str().unwrap_or("kein Token erhalten"),
        )),
    })
}

/// Microsoft's description of a failed sign-in, shortened, with what to do for the usual mistakes.
fn sign_in_error(description: &str) -> String {
    let first = description.lines().next().unwrap_or_default();
    let advice = [
        (
            "AADSTS7000218",
            "Die Redirect URI muss unter „Mobile and desktop applications“ stehen, nicht unter „Web“.",
        ),
        (
            "AADSTS50011",
            "In der App-Registrierung fehlt die Redirect URI http://localhost.",
        ),
        ("AADSTS700016", "Anwendungs-ID oder Verzeichnis-ID stimmt nicht."),
        ("AADSTS90002", "Die Verzeichnis-ID stimmt nicht."),
        ("AADSTS65001", "Die Zustimmung zu den Berechtigungen fehlt."),
    ]
    .iter()
    .find(|(code, _)| first.contains(code))
    .map_or("", |(_, advice)| advice);
    format!("Anmeldung abgelehnt. {advice} {first}").replace("  ", " ")
}

/// 32 random bytes as text, for the verifier and the state.
fn random_text() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| format!("Kein Zufall vom System: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(test)]
mod tests;
