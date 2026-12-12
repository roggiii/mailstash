//! Signature check of an update payload.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, VerifyingKey};

use crate::Error;

/// What is signed: a fixed label, the payload's file name, and its bytes. The name carries the
/// app, version and platform, so a valid old payload cannot be passed off under a newer name.
pub fn signed_message(name: &str, data: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(data.len() + name.len() + 32);
    message.extend_from_slice(b"mailstash-update-v1\n");
    message.extend_from_slice(name.as_bytes());
    message.push(b'\n');
    message.extend_from_slice(data);
    message
}

/// Checks the base64 signature `sig_b64` of `data` published as `name` against `public_key`.
pub fn verify(name: &str, data: &[u8], sig_b64: &[u8], public_key: &[u8; 32]) -> Result<(), Error> {
    let text = std::str::from_utf8(sig_b64).map_err(|_| Error::BadSignature)?;
    let raw = STANDARD.decode(text.trim()).map_err(|_| Error::BadSignature)?;
    let raw: [u8; 64] = raw.try_into().map_err(|_| Error::BadSignature)?;
    let key = VerifyingKey::from_bytes(public_key).map_err(|_| Error::BadSignature)?;
    key.verify_strict(&signed_message(name, data), &Signature::from_bytes(&raw))
        .map_err(|_| Error::BadSignature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn sign(key: &SigningKey, name: &str, data: &[u8]) -> Vec<u8> {
        STANDARD
            .encode(key.sign(&signed_message(name, data)).to_bytes())
            .into_bytes()
    }

    #[test]
    fn a_payload_signed_with_our_key_passes() {
        let k = key(1);
        let sig = sign(&k, "mailstash-1.0.0-linux-x64.gz", b"payload");
        assert!(
            verify(
                "mailstash-1.0.0-linux-x64.gz",
                b"payload",
                &sig,
                &k.verifying_key().to_bytes()
            )
            .is_ok()
        );
    }

    #[test]
    fn changed_bytes_fail() {
        let k = key(1);
        let sig = sign(&k, "n.gz", b"payload");
        assert!(verify("n.gz", b"payloaD", &sig, &k.verifying_key().to_bytes()).is_err());
    }

    #[test]
    fn a_signature_from_another_key_fails() {
        let sig = sign(&key(2), "n.gz", b"payload");
        assert!(verify("n.gz", b"payload", &sig, &key(1).verifying_key().to_bytes()).is_err());
    }

    #[test]
    fn an_old_signed_payload_cannot_be_renamed_to_a_newer_version() {
        let k = key(1);
        let sig = sign(&k, "mailstash-1.0.0-linux-x64.gz", b"old build");
        assert!(
            verify(
                "mailstash-9.9.9-linux-x64.gz",
                b"old build",
                &sig,
                &k.verifying_key().to_bytes()
            )
            .is_err()
        );
    }

    #[test]
    fn garbage_in_place_of_a_signature_fails_without_panicking() {
        let pk = key(1).verifying_key().to_bytes();
        for sig in [&b""[..], b"not base64!!", b"AAAA", &[0xff, 0xfe]] {
            assert!(verify("n.gz", b"x", sig, &pk).is_err());
        }
    }
}
