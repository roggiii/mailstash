//! Opens S/MIME `smime.p7m` attachments that only carry a signature around the real message.
//!
//! Some dealers (and many German authorities) send each mail as one `smime.p7m` file: a CMS
//! `SignedData` envelope whose content is the original mail, PDF included. A signed envelope can be
//! opened without any key; an encrypted one cannot, and is reported as such. The signature itself is
//! not checked: this only looks inside.

#[derive(Debug, PartialEq, Eq)]
pub enum Smime {
    /// The original message (a MIME entity), taken out of the signature.
    Signed(Vec<u8>),
    /// `EnvelopedData`: needs the recipient's private key.
    Encrypted,
    Unsupported(&'static str),
}

const OID_SIGNED_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x02];
const OID_ENVELOPED_DATA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x03];

const TAG_OCTET_STRING: u8 = 0x04;
const TAG_OCTET_STRING_CONSTRUCTED: u8 = 0x24;
const TAG_OID: u8 = 0x06;
const TAG_SEQUENCE: u8 = 0x30;
const TAG_CONTEXT_0: u8 = 0xA0;

/// One BER element: its tag byte, its content and what follows it. BER allows lengths of
/// "indefinite" (ended by `00 00`), which mail software often produces, so DER-only parsers fail.
fn element(data: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *data.first()?;
    if tag & 0x1F == 0x1F {
        return None; // multi-byte tag numbers do not occur in CMS structure we read
    }
    let first_len = *data.get(1)?;
    if first_len == 0x80 {
        // Indefinite length: children until an end-of-contents marker.
        if tag & 0x20 == 0 {
            return None;
        }
        let mut pos = 2;
        loop {
            if data.get(pos..pos + 2)? == [0, 0] {
                return Some((tag, &data[2..pos], &data[pos + 2..]));
            }
            let (_, _, rest) = element(&data[pos..])?;
            pos = data.len() - rest.len();
        }
    }
    let (len, header) = if first_len < 0x80 {
        (usize::from(first_len), 2)
    } else {
        let n = usize::from(first_len & 0x7F);
        if n == 0 || n > 4 {
            return None;
        }
        let bytes = data.get(2..2 + n)?;
        (bytes.iter().fold(0usize, |acc, b| (acc << 8) | usize::from(*b)), 2 + n)
    };
    let end = header.checked_add(len)?;
    Some((tag, data.get(header..end)?, &data[end..]))
}

fn children(mut content: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut out = Vec::new();
    while !content.is_empty() {
        let (tag, inner, rest) = element(content)?;
        out.push((tag, inner));
        content = rest;
    }
    Some(out)
}

/// The bytes of an OCTET STRING, which BER may split into constructed chunks.
fn octets(tag: u8, content: &[u8], out: &mut Vec<u8>) -> Option<()> {
    match tag {
        TAG_OCTET_STRING => out.extend_from_slice(content),
        TAG_OCTET_STRING_CONSTRUCTED => {
            for (t, c) in children(content)? {
                octets(t, c, out)?;
            }
        }
        _ => return None,
    }
    Some(())
}

/// Some mail programs store the envelope as text: MIME headers (`Content-Type:
/// application/pkcs7-mime`, `Content-Transfer-Encoding: base64`), a blank line, then base64.
fn decode_text_form(bytes: &[u8]) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let text = std::str::from_utf8(bytes).ok()?;
    let body = if text.trim_start().to_ascii_lowercase().starts_with("content-") {
        let (_, body) = text.split_once("\r\n\r\n").or_else(|| text.split_once("\n\n"))?;
        body
    } else {
        text
    };
    let compact: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(compact).ok()
}

/// A clear-signed mail (`multipart/signed`): the content is readable as it is and the signature
/// sits beside it, so nothing has to be unpacked.
fn is_clear_signed(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2000)]).to_ascii_lowercase();
    let headers = head.replace("\r\n", "\n");
    let headers = headers.split("\n\n").next().unwrap_or("");
    headers.trim_start().starts_with("content-") && headers.contains("multipart/signed")
}

pub fn unwrap(bytes: &[u8]) -> Smime {
    if is_clear_signed(bytes) {
        return Smime::Signed(bytes.to_vec());
    }
    if bytes.first() != Some(&TAG_SEQUENCE)
        && let Some(decoded) = decode_text_form(bytes)
        // Only a decoded envelope counts: this also stops the call from ever repeating itself.
        && decoded.first() == Some(&TAG_SEQUENCE)
    {
        return unwrap(&decoded);
    }
    let Some((TAG_SEQUENCE, content_info, _)) = element(bytes) else {
        return Smime::Unsupported("keine S/MIME-Struktur");
    };
    let Some(parts) = children(content_info) else {
        return Smime::Unsupported("S/MIME-Struktur beschädigt");
    };
    let [(TAG_OID, oid), (TAG_CONTEXT_0, wrapped), ..] = parts.as_slice() else {
        return Smime::Unsupported("keine S/MIME-Struktur");
    };
    if *oid == OID_ENVELOPED_DATA {
        return Smime::Encrypted;
    }
    if *oid != OID_SIGNED_DATA {
        return Smime::Unsupported("unbekannter S/MIME-Typ");
    }
    // [0] { SEQUENCE SignedData { version, digestAlgorithms, encapContentInfo, ... } }
    let signed = children(wrapped)
        .and_then(|c| c.into_iter().next())
        .and_then(|(t, c)| (t == TAG_SEQUENCE).then(|| children(c)).flatten());
    let Some(signed) = signed else {
        return Smime::Unsupported("S/MIME-Struktur beschädigt");
    };
    let Some((TAG_SEQUENCE, encap)) = signed.get(2).copied() else {
        return Smime::Unsupported("S/MIME-Struktur beschädigt");
    };
    // encapContentInfo { OID data, [0] { OCTET STRING } }: the content is missing if it is detached.
    let content = children(encap)
        .and_then(|c| c.into_iter().find(|(t, _)| *t == TAG_CONTEXT_0))
        .and_then(|(_, c)| children(c))
        .and_then(|c| c.into_iter().next());
    let Some((tag, inner)) = content else {
        return Smime::Unsupported("Signatur ohne Inhalt (abgetrennt)");
    };
    let mut message = Vec::new();
    if octets(tag, inner, &mut message).is_none() {
        return Smime::Unsupported("S/MIME-Inhalt nicht lesbar");
    }
    Smime::Signed(message)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn der(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        match content.len() {
            n if n < 0x80 => out.push(n as u8),
            n if n < 0x100 => out.extend([0x81, n as u8]),
            n => out.extend([0x82, (n >> 8) as u8, n as u8]),
        }
        out.extend_from_slice(content);
        out
    }

    fn indefinite(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag, 0x80];
        out.extend_from_slice(content);
        out.extend([0, 0]);
        out
    }

    /// A CMS SignedData envelope around `message`; `chunked` stores it as BER octet-string chunks
    /// with indefinite lengths, the way mail software often does.
    pub(crate) fn p7m(message: &[u8], chunked: bool) -> Vec<u8> {
        let econtent = if chunked {
            let chunks: Vec<u8> = message.chunks(50).flat_map(|c| der(TAG_OCTET_STRING, c)).collect();
            indefinite(TAG_OCTET_STRING_CONSTRUCTED, &chunks)
        } else {
            der(TAG_OCTET_STRING, message)
        };
        let id_data = der(TAG_OID, &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x07, 0x01]);
        let encap = der(TAG_SEQUENCE, &[id_data, der(TAG_CONTEXT_0, &econtent)].concat());
        let signed = der(
            TAG_SEQUENCE,
            &[der(0x02, &[1]), der(0x31, &[]), encap, der(0x31, &[])].concat(),
        );
        let body = [der(TAG_OID, OID_SIGNED_DATA), der(TAG_CONTEXT_0, &signed)].concat();
        if chunked {
            indefinite(TAG_SEQUENCE, &body)
        } else {
            der(TAG_SEQUENCE, &body)
        }
    }

    #[test]
    fn the_message_is_taken_out_of_a_signed_envelope_in_both_encodings() {
        let message = b"Content-Type: text/plain\r\n\r\nHallo, hier ist die Rechnung. ".repeat(6);
        for chunked in [false, true] {
            assert_eq!(
                unwrap(&p7m(&message, chunked)),
                Smime::Signed(message.clone()),
                "chunked={chunked}"
            );
        }
    }

    #[test]
    fn encrypted_envelopes_are_reported_and_garbage_is_not_a_panic() {
        let enveloped = der(
            TAG_SEQUENCE,
            &[
                der(TAG_OID, OID_ENVELOPED_DATA),
                der(TAG_CONTEXT_0, &der(TAG_SEQUENCE, &[])),
            ]
            .concat(),
        );
        assert_eq!(unwrap(&enveloped), Smime::Encrypted);
        for junk in [
            &b""[..],
            b"nichts",
            &[0x30, 0x80],
            &[0x30, 0x84, 0xFF, 0xFF, 0xFF, 0xFF],
            &[0x30, 0x03, 0x06],
        ] {
            assert!(matches!(unwrap(junk), Smime::Unsupported(_)), "{junk:?}");
        }
    }

    #[test]
    fn an_envelope_stored_as_mime_text_with_base64_is_opened_too() {
        use base64::Engine as _;
        let message = b"Content-Type: text/plain\r\n\r\nRechnung im Umschlag".to_vec();
        let encoded = base64::engine::general_purpose::STANDARD.encode(p7m(&message, false));
        let wrapped: Vec<String> = encoded
            .as_bytes()
            .chunks(76)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect();
        let text = format!(
            "Content-Type: application/pkcs7-mime; smime-type=signed-data; name=smime.p7m\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n",
            wrapped.join("\r\n")
        );
        assert_eq!(unwrap(text.as_bytes()), Smime::Signed(message.clone()));
        assert_eq!(unwrap(wrapped.join("\n").as_bytes()), Smime::Signed(message));
    }

    #[test]
    fn a_clear_signed_mail_is_used_as_it_is() {
        let mail = b"Content-Type: multipart/signed; protocol=\"application/pkcs7-signature\"; boundary=\"X\"\r\n\r\n--X\r\nContent-Type: text/plain\r\n\r\nHallo\r\n--X--\r\n";
        assert_eq!(unwrap(mail), Smime::Signed(mail.to_vec()));
    }
}
