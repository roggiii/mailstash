//! Where a sign-in is kept between runs, for who wants to stay signed in.
//!
//! [`SystemVault`] is the store of the system (on Windows the credential manager), which encrypts
//! for the person who is logged in. Nothing of it is ever written into a file of the program.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Secrets by the id of the mailbox.
pub trait Vault: Send + Sync {
    fn load(&self, id: &str) -> Option<String>;
    fn store(&self, id: &str, secret: &str) -> Result<(), String>;
    fn forget(&self, id: &str);
}

/// The place of one mailbox in a vault: what an opened connection needs to stay signed in.
#[derive(Clone)]
pub struct Keep {
    pub vault: Arc<dyn Vault>,
    pub id: String,
}

/// The name the entries stand under.
const SERVICE: &str = "Mailstash";
/// Windows takes 2560 bytes in one entry and a token can be longer: it is kept in pieces.
const PIECE: usize = 2000;

/// The credential store of the system.
pub struct SystemVault;

fn entry(id: &str, piece: usize) -> Result<keyring::Entry, String> {
    keyring::Entry::new(SERVICE, &format!("{id}/{piece}")).map_err(|e| e.to_string())
}

/// Removes the pieces from `first` on.
fn drop_from(id: &str, first: usize) {
    for piece in first.. {
        if entry(id, piece).and_then(|e| e.delete_credential().map_err(|e| e.to_string())) != Ok(()) {
            break;
        }
    }
}

impl Vault for SystemVault {
    fn load(&self, id: &str) -> Option<String> {
        let mut bytes = Vec::new();
        for piece in 0.. {
            match entry(id, piece).ok()?.get_secret() {
                Ok(part) => bytes.extend(part),
                Err(keyring::Error::NoEntry) => break,
                Err(_) => return None,
            }
        }
        String::from_utf8(bytes).ok().filter(|secret| !secret.is_empty())
    }

    fn store(&self, id: &str, secret: &str) -> Result<(), String> {
        let mut pieces = 0;
        for part in secret.as_bytes().chunks(PIECE) {
            entry(id, pieces)?.set_secret(part).map_err(|e| e.to_string())?;
            pieces += 1;
        }
        drop_from(id, pieces);
        Ok(())
    }

    fn forget(&self, id: &str) {
        drop_from(id, 0);
    }
}

/// Lasts as long as the program: for tests, which must not touch the store of the system.
#[derive(Default)]
pub struct MemoryVault(Mutex<HashMap<String, String>>);

impl MemoryVault {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Vault for MemoryVault {
    fn load(&self, id: &str) -> Option<String> {
        self.entries().get(id).cloned()
    }

    fn store(&self, id: &str, secret: &str) -> Result<(), String> {
        self.entries().insert(id.into(), secret.into());
        Ok(())
    }

    fn forget(&self, id: &str) {
        self.entries().remove(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes into the real store of this computer and removes it again: run by hand with
    /// `cargo test --workspace -- --ignored the_system_store`.
    #[test]
    #[ignore = "writes into the credential store of the computer"]
    fn the_system_store_keeps_a_long_secret() {
        let id = "test-invented";
        let long = "x".repeat(5000);
        SystemVault.store(id, &long).unwrap();
        assert_eq!(SystemVault.load(id), Some(long));
        SystemVault.store(id, "short").unwrap();
        assert_eq!(SystemVault.load(id).as_deref(), Some("short"));
        SystemVault.forget(id);
        assert_eq!(SystemVault.load(id), None);
    }
}
