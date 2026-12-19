//! The opened mailbox: lists folders and the inbox, fetches mails as MIME, moves and forwards them.
//! Apart from those two and renewing the token only `GET`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use super::{Account, GRAPH, Token, Web, encode, refreshed};
use crate::{BATCH, Connection, Fetched, Keep, Progress};

/// Folders deeper than this are left out.
const DEEPEST: usize = 8;
/// What every list of folders asks for.
const FOLDER_FIELDS: &str = "$top=100&$select=id,displayName,childFolderCount";

pub(super) struct Inbox {
    web: Arc<dyn Web>,
    tenant: String,
    client: String,
    /// The address shown, and where Graph has the mailbox.
    mailbox: String,
    root: String,
    scopes: &'static str,
    token: Token,
    /// Folder path to the id Graph knows it by.
    ids: HashMap<String, String>,
    /// The folder mails are fetched from.
    folder: String,
    keep: Option<Keep>,
    fingerprint: String,
    remark: Option<String>,
    progress: Option<Arc<Progress>>,
    /// How many of the newest mails are fetched.
    limit: usize,
}

impl Inbox {
    pub(super) fn new(web: Arc<dyn Web>, account: &Account, mailbox: String, token: Token) -> Self {
        Self {
            web,
            tenant: account.tenant.to_string(),
            client: account.client.to_string(),
            mailbox,
            root: account.root(),
            scopes: account.open_scopes(),
            token,
            ids: HashMap::new(),
            folder: "Inbox".into(),
            keep: None,
            fingerprint: String::new(),
            remark: None,
            progress: None,
            limit: BATCH,
        }
    }

    /// What [`Connection::remark`] says and where the sign-in is kept.
    pub(super) fn keep(&mut self, keep: Option<Keep>, fingerprint: String, remark: Option<String>) {
        (self.keep, self.fingerprint, self.remark) = (keep, fingerprint, remark);
    }

    fn renew(&mut self) -> Result<(), String> {
        let again = || "Die Anmeldung ist abgelaufen: das Postfach neu öffnen.".to_string();
        let refresh = self.token.refresh.clone().ok_or_else(again)?;
        let web = self.web.as_ref();
        self.token = refreshed(web, &self.tenant, &self.client, self.scopes, &refresh)??;
        // Microsoft gives a new one each time. Not put back once the person has taken it away.
        if let Some(keep) = &self.keep
            && keep.vault.load(&keep.id).is_some()
            && let Some(refresh) = &self.token.refresh
            && let Err(why) = keep.vault.store(&keep.id, &format!("{}\n{refresh}", self.fingerprint))
        {
            self.remark = Some(format!("Anmeldung nicht gespeichert: {why}"));
        }
        Ok(())
    }

    /// The body at `url`; an expired token is renewed once. `what` names the request in an error.
    fn get(&mut self, what: &str, url: &str) -> Result<Vec<u8>, String> {
        let mut answer = self.web.get_bytes(url, &self.token.access)?;
        if answer.0 == 401 {
            self.renew()?;
            answer = self.web.get_bytes(url, &self.token.access)?;
        }
        let (status, body) = answer;
        if status == 200 {
            return Ok(body);
        }
        Err(format!("{what} von {}: HTTP {status}{}", self.mailbox, reason(&body)))
    }
}

impl Inbox {
    /// All entries of a list, page after page.
    fn all(&mut self, what: &str, url: String) -> Result<Vec<Value>, String> {
        let mut entries = Vec::new();
        let mut next = Some(url);
        while let Some(url) = next {
            let body = self.get(what, &url)?;
            let mut page: Value = serde_json::from_slice(&body).map_err(|_| format!("{what} nicht lesbar"))?;
            match page["value"].take() {
                Value::Array(list) => entries.extend(list),
                _ => return Err(format!("{what} nicht lesbar")),
            }
            // The token goes to Graph only, whatever the answer names.
            next = page["@odata.nextLink"]
                .as_str()
                .filter(|link| link.starts_with(&format!("{GRAPH}/")))
                .map(str::to_string);
        }
        Ok(entries)
    }

    /// Adds these folders and what is inside them to `out`, below `parent`.
    fn walk(&mut self, list: Vec<Value>, parent: &str, inbox: &str, out: &mut Vec<String>) -> Result<(), String> {
        for folder in list {
            let id = folder["id"].as_str().unwrap_or_default();
            let name = folder["displayName"].as_str().unwrap_or_default().replace('/', "-");
            if id.is_empty() || name.is_empty() {
                continue;
            }
            let path = if parent.is_empty() && id == inbox {
                "Inbox".to_string()
            } else if parent.is_empty() {
                name
            } else {
                format!("{parent}/{name}")
            };
            out.push(path.clone());
            self.ids.insert(path.clone(), id.to_string());
            let depth = path.matches('/').count() + 1;
            if folder["childFolderCount"].as_u64().unwrap_or(0) > 0 && depth < DEEPEST {
                let url = format!("{}/mailFolders/{}/childFolders?{FOLDER_FIELDS}", self.root, encode(id));
                let inside = self.all("Liste der Ordner", url)?;
                self.walk(inside, &path, inbox, out)?;
            }
        }
        Ok(())
    }
}

/// What Graph says about a refused request: its error code and sentence.
fn reason(body: &[u8]) -> String {
    let json: Value = serde_json::from_slice(body).unwrap_or_default();
    let text: Vec<&str> = [&json["error"]["code"], &json["error"]["message"]]
        .into_iter()
        .filter_map(Value::as_str)
        .filter(|t| !t.is_empty())
        .collect();
    if text.is_empty() {
        " ohne Begründung".to_string()
    } else {
        format!(" – {}", text.join(": "))
    }
}

impl Inbox {
    /// A request that changes something; an expired token is renewed once.
    fn write(&mut self, url: &str, body: &str, patch: bool) -> Result<(u16, Vec<u8>), String> {
        let send = |inbox: &Self| {
            if patch {
                inbox.web.patch_json(url, &inbox.token.access, body)
            } else {
                inbox.web.post_json(url, &inbox.token.access, body)
            }
        };
        let answer = send(self)?;
        if answer.0 != 401 {
            return Ok(answer);
        }
        self.renew()?;
        send(self)
    }
}

/// `text` as HTML: nothing in it is read as a tag.
fn as_html(text: &str) -> String {
    let safe = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!("<div>{}</div><br>", safe.replace("\r\n", "\n").replace('\n', "<br>"))
}

/// The body of a draft with `text` on top of it.
fn with_text(draft: &Value, text: &str) -> Value {
    let content = draft["body"]["content"].as_str().unwrap_or_default();
    let html = draft["body"]["contentType"]
        .as_str()
        .is_some_and(|t| t.eq_ignore_ascii_case("html"));
    let content = if html {
        // Inside the body of the page, when it has one.
        let start = content.to_ascii_lowercase().find("<body");
        let at = start.and_then(|s| content[s..].find('>').map(|end| s + end + 1));
        let (head, rest) = content.split_at(at.unwrap_or(0));
        format!("{head}{}{rest}", as_html(text))
    } else {
        format!("{text}\n\n{content}")
    };
    serde_json::json!({ "body": { "contentType": if html { "html" } else { "text" }, "content": content } })
}

impl Connection for Inbox {
    /// Microsoft makes the forward, as Outlook does, as a draft; the words go into it, and it is
    /// sent. When that fails the draft stays in the drafts folder.
    fn forward(&mut self, id: &str, to: &str, subject: &str, text: &str) -> Result<(), String> {
        let message = serde_json::json!({
            "toRecipients": [{ "emailAddress": { "address": to } }],
            "subject": subject,
        });
        let url = format!("{}/messages/{}/createForward", self.root, encode(id));
        let body = serde_json::json!({ "message": message }).to_string();
        let (status, answer) = self.write(&url, &body, false)?;
        if status != 201 {
            return Err(format!(
                "Weiterleitung nicht angelegt: HTTP {status}{}",
                reason(&answer)
            ));
        }
        let draft: Value = serde_json::from_slice(&answer).unwrap_or_default();
        let draft_id = draft["id"].as_str().ok_or("Entwurf nicht lesbar")?;
        let url = format!("{}/messages/{}", self.root, encode(draft_id));
        let left = "der Entwurf liegt in „Entwürfe“";
        if !text.trim().is_empty() {
            let body = with_text(&draft, text.trim_end()).to_string();
            let (status, answer) = self.write(&url, &body, true)?;
            if status != 200 {
                return Err(format!(
                    "Text nicht eingefügt, {left}: HTTP {status}{}",
                    reason(&answer)
                ));
            }
        }
        // Without an answer it may or may not be on its way.
        let (status, answer) = self
            .write(&format!("{url}/send"), "{}", false)
            .map_err(|e| format!("Unklar, ob gesendet (in „Gesendete Elemente“ nachsehen): {e}"))?;
        if status != 202 {
            return Err(format!("Nicht gesendet, {left}: HTTP {status}{}", reason(&answer)));
        }
        Ok(())
    }

    fn move_mail(&mut self, id: &str, folder: &str) -> Result<(), String> {
        let target = self
            .ids
            .get(folder)
            .ok_or_else(|| format!("Ordner {folder} gibt es im Postfach nicht"))?;
        let body = serde_json::json!({ "destinationId": target }).to_string();
        let url = format!("{}/messages/{}/move", self.root, encode(id));
        let mut answer = self.web.post_json(&url, &self.token.access, &body)?;
        if answer.0 == 401 {
            self.renew()?;
            answer = self.web.post_json(&url, &self.token.access, &body)?;
        }
        match answer {
            (200 | 201, _) => Ok(()),
            (status, body) => Err(format!("Nicht verschoben: HTTP {status}{}", reason(&body))),
        }
    }

    fn locate(&mut self, id: &str) -> Result<Option<String>, String> {
        let url = format!("{}/messages/{}?$select=parentFolderId", self.root, encode(id));
        let mut answer = self.web.get_bytes(&url, &self.token.access)?;
        if answer.0 == 401 {
            self.renew()?;
            answer = self.web.get_bytes(&url, &self.token.access)?;
        }
        match answer {
            (404, _) => Ok(None),
            (200, body) => {
                let mail: Value = serde_json::from_slice(&body).unwrap_or_default();
                let parent = mail["parentFolderId"].as_str().ok_or("Ordner der Mail nicht lesbar")?;
                let path = self.ids.iter().find(|(_, id)| *id == parent);
                Ok(Some(path.map_or("einem anderen Ordner", |(path, _)| path).to_string()))
            }
            (status, body) => Err(format!("Mail nicht gefunden: HTTP {status}{}", reason(&body))),
        }
    }

    fn mail(&mut self, id: &str) -> Result<Vec<u8>, String> {
        let url = format!("{}/messages/{}/$value", self.root, encode(id));
        self.get("Inhalt einer Mail", &url)
    }

    fn remark(&self) -> Option<String> {
        self.remark.clone()
    }

    fn label(&self) -> String {
        format!("Microsoft {}", self.mailbox)
    }

    fn folders(&mut self) -> Result<Vec<String>, String> {
        let body = self.get("Posteingang", &format!("{}/mailFolders/inbox?$select=id", self.root))?;
        let inbox: Value = serde_json::from_slice(&body).unwrap_or_default();
        let inbox = inbox["id"].as_str().ok_or("Posteingang nicht lesbar")?.to_string();
        let mut top = self.all("Liste der Ordner", format!("{}/mailFolders?{FOLDER_FIELDS}", self.root))?;
        // The inbox first, the others as the server has them.
        top.sort_by_key(|folder| folder["id"].as_str() != Some(inbox.as_str()));
        let mut paths = Vec::new();
        self.walk(top, "", &inbox, &mut paths)?;
        Ok(paths)
    }

    fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    fn watch(&mut self, progress: Arc<Progress>) {
        self.progress = Some(progress);
    }

    fn work_in(&mut self, folder: &str) {
        self.folder = folder.into();
    }

    fn fetch(&mut self, known: &HashSet<String>) -> Result<Vec<Fetched>, String> {
        let user = self.root.clone();
        let limit = self.limit;
        let folder = match self.folder.as_str() {
            "Inbox" => "inbox".to_string(),
            path => encode(
                self.ids
                    .get(path)
                    .ok_or_else(|| format!("Ordner {path} nicht gefunden"))?,
            ),
        };
        let url =
            format!("{user}/mailFolders/{folder}/messages?$top={limit}&$orderby=receivedDateTime%20desc&$select=id");
        let list = self.get("Liste der Mails", &url)?;
        let unreadable = "Liste der Mails nicht lesbar";
        let list: Value = serde_json::from_slice(&list).map_err(|_| unreadable.to_string())?;
        let ids: Vec<String> = list["value"]
            .as_array()
            .ok_or(unreadable)?
            .iter()
            .filter_map(|m| m["id"].as_str().map(str::to_string))
            .collect();
        if let Some(progress) = &self.progress {
            progress.set_total(ids.iter().filter(|id| !known.contains(*id)).count());
        }
        ids.into_iter()
            .map(|id| {
                if self.progress.as_ref().is_some_and(|p| p.is_cancelled()) {
                    return Err("Abgebrochen".to_string());
                }
                let mime = if known.contains(&id) {
                    None
                } else {
                    let url = format!("{user}/messages/{}/$value", encode(&id));
                    let body = self.get("Inhalt einer Mail", &url)?;
                    if let Some(progress) = &self.progress {
                        progress.step();
                    }
                    Some(body)
                };
                Ok(Fetched { id, mime })
            })
            .collect()
    }
}
