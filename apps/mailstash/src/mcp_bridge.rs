//! `mailstash --mcp`: lets a client that starts its servers as programs (the Claude app) use the
//! program's MCP server. It speaks MCP over stdin and stdout, starts Mailstash when it is not
//! running, and passes every message on to the local HTTP server with its key.

use std::io::{BufRead, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::time::{Duration, Instant};

use mailstash_ui::{MCP_KEY_FILE, MCP_PORT, mcp_without_program};
use serde_json::{Value, json};

/// How long a started Mailstash may take until its server answers.
const START_WAIT: Duration = Duration::from_secs(40);
const ANSWER_WAIT: Duration = Duration::from_secs(30);

/// Runs until the client closes stdin. The working directory is already the data folder.
pub fn run() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = forward(&line) {
            let _ = writeln!(stdout, "{answer}");
            let _ = stdout.flush();
        }
    }
}

/// The answer to one message, or none for a notification.
fn forward(line: &str) -> Option<String> {
    let message = serde_json::from_str::<Value>(line).ok();
    // Listing the tools needs no program: Mailstash is only started when a tool is used.
    if let Some(answer) = message.as_ref().and_then(mcp_without_program) {
        return Some(answer.to_string());
    }
    let id = message.and_then(|m| m.get("id").cloned());
    match post(line) {
        Ok((200, body)) => Some(body.trim().to_owned()),
        Ok((202, _)) => None,
        Ok((status, _)) => id.map(|id| error(&id, &format!("Mailstash answered with HTTP {status}"))),
        Err(why) => id.map(|id| error(&id, &why)),
    }
}

fn error(id: &Value, text: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": text } }).to_string()
}

/// Sends `body` to the server, starting Mailstash first when nothing listens.
fn post(body: &str) -> Result<(u16, String), String> {
    if TcpStream::connect((Ipv4Addr::LOCALHOST, MCP_PORT)).is_err() {
        start_mailstash()?;
    }
    let key = std::fs::read_to_string(MCP_KEY_FILE)
        .map_err(|e| format!("the key file {MCP_KEY_FILE} cannot be read: {e}"))?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, MCP_PORT)).map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(ANSWER_WAIT));
    let request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{MCP_PORT}\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nAccept: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        key.trim(),
        body.len()
    );
    stream.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&raw);
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("no answer from Mailstash")?;
    let body = text.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    Ok((status, body.to_owned()))
}

/// Starts Mailstash with its MCP server on, apart from this process, and waits for the port.
fn start_mailstash() -> Result<(), String> {
    if another_mailstash_runs() {
        return Err(
            "Mailstash läuft, aber der MCP-Server ist aus: in Mailstash unter Einstellungen \
                    den MCP-Server einschalten"
                .into(),
        );
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = std::process::Command::new(exe);
    command
        .arg("--mcp-on")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: the program outlives the client.
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    command
        .spawn()
        .map_err(|e| format!("Mailstash cannot be started: {e}"))?;
    let start = Instant::now();
    while start.elapsed() < START_WAIT {
        if TcpStream::connect((Ipv4Addr::LOCALHOST, MCP_PORT)).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Err("Mailstash did not open its MCP server in time".into())
}

/// Whether a Mailstash window other than this process is open. Starting a second one would use
/// the same files. Only known on Windows; elsewhere it is assumed that none runs.
fn another_mailstash_runs() -> bool {
    if !cfg!(windows) {
        return false;
    }
    let Some(name) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_name().map(|n| n.to_string_lossy().into_owned()))
    else {
        return false;
    };
    let filter = format!("IMAGENAME eq {name}");
    let Ok(output) = std::process::Command::new("tasklist")
        .args(["/FI", &filter, "/FO", "CSV", "/NH"])
        .output()
    else {
        return false;
    };
    let own = std::process::id().to_string();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split("\",\"").nth(1))
        .any(|pid| pid != own)
}
