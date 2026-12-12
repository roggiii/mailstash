//! Self-update, with no dependency on any other framework.
//!
//! What is trusted, in order:
//! 1. Only HTTPS to `api.github.com`, to `github.com/<repo>/releases/download/` and to the hosts
//!    GitHub redirects downloads to ([`http::allowed`]).
//! 2. Only a payload whose Ed25519 signature checks against the public key built into the app
//!    ([`verify::verify`]). The signature covers the payload's file name (so the version and
//!    platform) as well as its bytes, so an old signed payload cannot pass for a newer one.
//! 3. Only a version strictly newer than the running one ([`release::latest_newer`]); drafts and
//!    pre-releases are never offered.
//!
//! Nothing is written next to the running program before all of that has passed.

pub mod apply;
pub mod http;
pub mod release;
pub mod updater;
pub mod verify;

pub use http::{Http, UreqHttp};
pub use release::{Arch, Asset, Os, Platform, Release};
pub use updater::{Config, Status, Updater};

/// Why an update step failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The network, or GitHub, did not answer as needed.
    #[error("network: {0}")]
    Network(String),
    /// A URL outside what the updater may talk to.
    #[error("blocked address: {0}")]
    Blocked(String),
    /// The release list or a file was not what it should be.
    #[error("invalid data: {0}")]
    Invalid(String),
    /// The signature does not match the public key.
    #[error("signature check failed")]
    BadSignature,
    /// Writing or replacing files failed.
    #[error("install: {0}")]
    Install(String),
}
