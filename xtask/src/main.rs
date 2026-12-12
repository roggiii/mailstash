//! Repository tasks.
//!
//! - `cargo xtask ci`: the checks CI runs, so "green locally" means "green in CI".
//! - `cargo xtask keygen <file>`: makes the update signing key (once per project).
//! - `cargo xtask update-payload <program> <out-dir>`: packs and signs one release payload.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signer, SigningKey};
use mailstash_update::release::{Platform, payload_name};
use mailstash_update::verify::signed_message;

const STEPS: &[(&str, &[&str])] = &[
    ("format", &["fmt", "--all", "--check"]),
    (
        "lint",
        &["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"],
    ),
    ("test", &["test", "--workspace"]),
];

/// The environment variable that holds the private update key in CI (a GitHub secret).
const KEY_VAR: &str = "MAILSTASH_UPDATE_KEY";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["ci"] => ci(),
        ["keygen", file] => keygen(Path::new(file)),
        ["update-payload", program, out_dir] => update_payload(Path::new(program), Path::new(out_dir)),
        _ => Err("usage: cargo xtask ci | keygen <file> | update-payload <program> <out-dir>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}

fn ci() -> Result<(), String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    for (name, args) in STEPS {
        eprintln!("==> {name}: cargo {}", args.join(" "));
        let status = Command::new(&cargo)
            .args(*args)
            .status()
            .map_err(|e| format!("cannot run cargo for `{name}`: {e}"))?;
        if !status.success() {
            return Err(format!("step `{name}` failed ({status})"));
        }
    }
    eprintln!("xtask: all checks passed");
    Ok(())
}

/// Writes a new private key to `file` (never overwriting one) and prints the public key to paste
/// into `UPDATE_PUBLIC_KEY`. The private key is never printed: keep the file out of the repository
/// and store its content as the GitHub secret `MAILSTASH_UPDATE_KEY`.
fn keygen(file: &Path) -> Result<(), String> {
    let mut seed = [0u8; 32];
    getrandom::fill(&mut seed).map_err(|e| format!("no system randomness: {e}"))?;
    let key = SigningKey::from_bytes(&seed);
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .map_err(|e| {
            format!(
                "cannot create {} (an existing key is never overwritten): {e}",
                file.display()
            )
        })?;
    out.write_all(STANDARD.encode(seed).as_bytes())
        .map_err(|e| e.to_string())?;
    let public = key.verifying_key().to_bytes();
    println!(
        "Private key written to {}. Keep it secret and out of git.",
        file.display()
    );
    println!("Public key, for UPDATE_PUBLIC_KEY in crates/core/src/lib.rs:");
    println!("{public:?}");
    Ok(())
}

fn signing_key() -> Result<SigningKey, String> {
    let text = std::env::var(KEY_VAR).map_err(|_| format!("{KEY_VAR} is not set"))?;
    let seed = STANDARD
        .decode(text.trim())
        .map_err(|_| format!("{KEY_VAR} is not base64"))?;
    let seed: [u8; 32] = seed.try_into().map_err(|_| format!("{KEY_VAR} must hold 32 bytes"))?;
    Ok(SigningKey::from_bytes(&seed))
}

/// A payload signed with another key would be built and released as usual, but every installed app
/// would reject it. So the build stops here.
fn check_key_pair(key: &SigningKey, public: &[u8; 32]) -> Result<(), String> {
    if key.verifying_key().to_bytes() == *public {
        Ok(())
    } else {
        Err(format!(
            "{KEY_VAR} does not belong to UPDATE_PUBLIC_KEY in crates/core/src/lib.rs"
        ))
    }
}

/// Gzips `program`, names it `mailstash-<version>-<os>-<arch>.gz` for this platform and writes it and
/// its `.sig` into `out_dir`.
fn update_payload(program: &Path, out_dir: &Path) -> Result<(), String> {
    let key = signing_key()?;
    check_key_pair(&key, &mailstash_core::UPDATE_PUBLIC_KEY)?;
    let platform = Platform::current().ok_or("this platform has no update payload")?;
    let version = semver::Version::parse(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string())?;
    let name = payload_name("mailstash", &version, platform);

    let bytes = std::fs::read(program).map_err(|e| format!("cannot read {}: {e}", program.display()))?;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&bytes).map_err(|e| e.to_string())?;
    let payload = encoder.finish().map_err(|e| e.to_string())?;
    let signature = STANDARD.encode(key.sign(&signed_message(&name, &payload)).to_bytes());

    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let target: PathBuf = out_dir.join(&name);
    std::fs::write(&target, &payload).map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join(format!("{name}.sig")), signature).map_err(|e| e.to_string())?;
    println!("wrote {} and its signature", target.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_of_the_built_in_public_key_may_sign() {
        let key = SigningKey::from_bytes(&[7; 32]);
        assert!(check_key_pair(&key, &key.verifying_key().to_bytes()).is_ok());
        assert!(check_key_pair(&key, &[0; 32]).is_err());
    }
}
