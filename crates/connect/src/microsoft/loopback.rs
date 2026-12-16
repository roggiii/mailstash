//! The way back from the browser: a listener on this computer, and percent-encoding.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::sign_in_error;
use crate::TestRun;

/// How long the program waits for the sign-in in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// The sockets the browser comes back to. `localhost` may mean IPv4 or IPv6, so both are tried.
pub(super) struct Listeners {
    pub(super) port: u16,
    sockets: Vec<TcpListener>,
}

impl Listeners {
    pub(super) fn open() -> Result<Self, String> {
        let failed = |e: std::io::Error| format!("Kein lokaler Port für die Anmeldung: {e}");
        let v4 = TcpListener::bind("127.0.0.1:0").map_err(failed)?;
        let port = v4.local_addr().map_err(failed)?.port();
        let mut sockets = vec![v4];
        sockets.extend(TcpListener::bind(("::1", port)));
        for socket in &sockets {
            socket.set_nonblocking(true).map_err(failed)?;
        }
        Ok(Self { port, sockets })
    }

    pub(super) fn wait_for_code(&self, state: &str, run: &TestRun) -> Result<String, String> {
        let end = Instant::now() + SIGN_IN_TIMEOUT;
        while Instant::now() < end {
            if run.cancel.load(Ordering::Relaxed) {
                return Err("Abgebrochen".into());
            }
            for socket in &self.sockets {
                match socket.accept() {
                    Ok((stream, _)) => {
                        if let Some(result) = handle(stream, state) {
                            return result;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) => return Err(format!("Anmeldung nicht empfangen: {e}")),
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("Keine Anmeldung innerhalb von fünf Minuten".into())
    }
}

/// Answers one request of the browser. `None` when it is not the answer to this sign-in.
fn handle(mut stream: TcpStream, state: &str) -> Option<Result<String, String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    // Read the headers too: closing with unread input can reset the connection.
    let mut header = String::new();
    while reader.read_line(&mut header).ok()? > 2 {
        header.clear();
    }
    let target = line.split_whitespace().nth(1)?;
    let query = target.split_once('?').map_or("", |(_, q)| q);
    let param = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| decode(value))
    };
    let result = if param("state").as_deref() != Some(state) {
        None
    } else if let Some(code) = param("code") {
        Some(Ok(code))
    } else {
        param("error").map(|error| Err(sign_in_error(&param("error_description").unwrap_or(error))))
    };
    let (status, text) = match &result {
        Some(Ok(_)) => ("200 OK", "Angemeldet. Dieses Fenster kann geschlossen werden."),
        Some(Err(_)) => (
            "200 OK",
            "Die Anmeldung hat nicht geklappt. Näheres steht in Mailstash.",
        ),
        None => ("404 Not Found", ""),
    };
    let page = format!("<!doctype html><meta charset=\"utf-8\"><title>Mailstash</title><p>{text}</p>");
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    result
}

/// Percent-encodes everything but the unreserved characters.
pub(super) fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub(super) fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        rest = tail;
        match first {
            b'+' => bytes.push(b' '),
            b'%' => match tail
                .get(..2)
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            {
                Some(byte) => {
                    bytes.push(byte);
                    rest = &tail[2..];
                }
                None => bytes.push(b'%'),
            },
            other => bytes.push(other),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
