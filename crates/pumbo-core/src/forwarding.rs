//! Extension point: passing the player's identity to the backend.

use crate::profile::ForwardedPlayer;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ForwardingError {
    #[error("backend asked for unsupported forwarding version {0}")]
    UnsupportedVersion(u8),
    #[error("{0}")]
    Other(String),
}

/// A shared secret. Its text leaves only through [`Secret::expose`]: no
/// `Display`, no serializer, and `Debug` shows nothing of it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    /// The text, for writing it into a server's own config. Nothing else
    /// may call this (`only_server_files_read_a_secret` keeps the list).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What a server sets in its own config to accept a mode: the mode's name
/// and its shared secret, when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendForwarding {
    pub mode: String,
    pub secret: Option<Secret>,
}

/// How the identity is passed on (modern, legacy, none, future ones).
/// The module gets two hooks in the login to the backend; both default to
/// "change nothing", so a new mode implements only what it uses.
pub trait ForwardingMode: Send + Sync + std::fmt::Debug {
    /// Module name from the config.
    fn name(&self) -> &str;

    /// Address in the `intention` packet to the backend (legacy appends data here).
    fn handshake_address(&self, original: &str, _player: &ForwardedPlayer) -> String {
        original.to_string()
    }

    /// Answer to the backend's `custom_query` in the login phase. `None` means
    /// "not my channel" (the proxy then answers "not understood").
    fn answer_login_query(
        &self,
        _channel: &str,
        _data: &[u8],
        _player: &ForwardedPlayer,
    ) -> Option<Result<Vec<u8>, ForwardingError>> {
        None
    }

    /// Whether the backend must ask for the identity during login. A backend
    /// that finishes login without asking is misconfigured (it would see the
    /// proxy's address and an offline UUID), so the proxy refuses it.
    fn expects_login_query(&self) -> bool {
        false
    }

    /// Whether the mode needs a local backend (otherwise the proxy refuses to start, §3.1).
    fn requires_local_backend(&self) -> bool {
        false
    }

    /// What a server the proxy sets up itself writes into its config.
    /// `None`: the mode needs nothing on the server.
    fn backend_setup(&self) -> Option<BackendForwarding> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_shows_nothing_of_itself() {
        use std::hash::{BuildHasher as _, Hasher as _};
        let random = std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish();
        let text = format!("secret-{random:016x}");
        let secret = Secret::new(text.clone());
        assert!(!format!("{secret:?}").contains(&text));
        let setup = BackendForwarding {
            mode: "modern".into(),
            secret: Some(secret.clone()),
        };
        assert!(!format!("{setup:?}").contains(&text));
        assert_eq!(secret.expose(), text);
        assert_eq!(secret, Secret::new(text));
    }
}
