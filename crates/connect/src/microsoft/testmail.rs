//! A mail of our own for the tests against a real mailbox. Only built with the feature
//! `test-mail`: the program itself never creates and never deletes a mail.

use serde_json::Value;

use super::{Account, Microsoft, Token, UreqWeb, Web, encode};
use crate::{Keep, Values};

/// Made in the inbox, never sent. Dropping it moves it to the deleted items, wherever it was.
pub struct TestMail {
    pub id: String,
    url: String,
    token: String,
}

impl TestMail {
    /// Signs in with the kept sign-in of the mailbox; `connector` is its connector id.
    pub fn create(connector: &str, values: &Values, keep: &Keep) -> Result<Self, String> {
        let account = Account::read(values, connector == "microsoft_privat")?;
        let token: Token = Microsoft::new()
            .kept(&account, Some(keep))?
            .ok_or("no kept sign-in: open the mailbox once in the program")?;
        let root = account.root();
        let body = serde_json::json!({
            "subject": "Mailstash Testmail",
            "body": { "contentType": "text", "content": "Von einem Test angelegt, nie gesendet." },
        });
        let inbox = format!("{root}/mailFolders/inbox/messages");
        let (status, answer) = UreqWeb::new().post_json(&inbox, &token.access, &body.to_string())?;
        let mail: Value = serde_json::from_slice(&answer).unwrap_or_default();
        let id = mail["id"]
            .as_str()
            .filter(|_| status == 201)
            .ok_or_else(|| format!("test mail not created: HTTP {status}"))?;
        Ok(Self {
            id: id.into(),
            url: format!("{root}/messages/{}", encode(id)),
            token: token.access,
        })
    }
}

impl Drop for TestMail {
    fn drop(&mut self) {
        // Deleting a draft that was never sent does not put it among the deleted items; moving does.
        let url = format!("{}/move", self.url);
        let body = serde_json::json!({ "destinationId": "deleteditems" });
        match UreqWeb::new().post_json(&url, &self.token, &body.to_string()) {
            Ok((201, _)) => println!("test mail moved to the deleted items"),
            Ok((status, _)) => println!("test mail NOT removed: HTTP {status}"),
            Err(why) => println!("test mail NOT removed: {why}"),
        }
    }
}
