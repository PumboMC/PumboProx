//! Forwarding profiles: the mode a login to each server uses.

use std::collections::BTreeMap;
use std::sync::Arc;

use pumbo_core::forwarding::ForwardingMode;
use pumbo_core::registry::{ModuleConfig, ModuleError, ModuleRegistry};
use pumbo_forwarding::modern::{NO_CREATE, PROFILE};

use crate::config::Config;
use crate::server::Runtime;

/// The profile every server gets that names none: the `forwarding` section.
pub const DEFAULT_PROFILE: &str = "default";

/// The forwarding profiles and the mode of every server.
#[derive(Debug, Clone)]
pub struct Forwarding {
    default: Arc<dyn ForwardingMode>,
    /// `forwarding-profiles`.
    named: BTreeMap<String, Arc<dyn ForwardingMode>>,
}

/// A section as its mode's factory gets it: without the proxy's own keys
/// from the owner's text, with [`PROFILE`] for a profile of
/// `forwarding-profiles` and [`NO_CREATE`] for `check-config`.
fn section(rest: &ModuleConfig, profile: Option<&str>, check_only: bool) -> ModuleConfig {
    let mut cfg = rest.clone();
    cfg.remove(PROFILE);
    cfg.remove(NO_CREATE);
    if let Some(name) = profile {
        cfg.insert(PROFILE.into(), name.into());
    }
    if check_only {
        cfg.insert(NO_CREATE.into(), true.into());
    }
    cfg
}

impl Forwarding {
    pub(super) fn build(reg: &ModuleRegistry, cfg: &Config) -> Result<Self, ModuleError> {
        let fwd = section(&cfg.forwarding.rest, None, cfg.check_only);
        let default = (reg.forwarding.get(&cfg.forwarding.mode)?)(&fwd)?;
        let mut named = BTreeMap::new();
        for (name, p) in &cfg.forwarding_profiles {
            let keys = section(&p.rest, Some(name), cfg.check_only);
            let mode = reg
                .forwarding
                .get(&p.mode)
                .and_then(|factory| factory(&keys))
                .map_err(|e| ModuleError::Config {
                    name: format!("forwarding-profiles.{name}"),
                    message: e.to_string(),
                })?;
            named.insert(name.clone(), mode);
        }
        Ok(Self { default, named })
    }

    /// The mode a login to `server` uses.
    pub fn of(&self, _server: &str) -> &Arc<dyn ForwardingMode> {
        &self.default
    }

    /// The mode of the `forwarding` section.
    pub fn default_profile(&self) -> &Arc<dyn ForwardingMode> {
        &self.default
    }

    /// Every profile but `default`, by name.
    pub fn named(&self) -> impl Iterator<Item = (&str, &Arc<dyn ForwardingMode>)> {
        self.named.iter().map(|(name, mode)| (name.as_str(), mode))
    }

    /// Pairs of profiles with one secret, as warnings for the start and a reload.
    pub fn shared_secrets(&self) -> Vec<String> {
        let secrets: Vec<_> = std::iter::once((DEFAULT_PROFILE, &self.default))
            .chain(self.named())
            .map(|(name, mode)| (name, mode.backend_setup().and_then(|b| b.secret)))
            .collect();
        let mut out = Vec::new();
        for (i, (a, first)) in secrets.iter().enumerate() {
            for (b, second) in secrets.iter().skip(i + 1) {
                if first.is_some() && first == second {
                    out.push(format!(
                        "forwarding profiles {a} and {b} have the same secret: a leak of one opens the servers of both"
                    ));
                }
            }
        }
        out
    }
}

/// What `check-config` prints about forwarding: the default mode, then a
/// line per other profile. Never a secret.
pub fn forwarding_lines(rt: &Runtime) -> Vec<String> {
    let f = &rt.modules.forwarding;
    let mut lines = vec![format!("forwarding: {}", f.default_profile().name())];
    for (name, mode) in f.named() {
        let unchecked = if mode.requires_local_backend() {
            ", the server does not check players"
        } else {
            ""
        };
        lines.push(format!(
            "forwarding profile {name}: {}{unchecked} (no server uses it)",
            mode.name()
        ));
    }
    lines
}

/// The relative secret files of the `forwarding` section and of every
/// profile, for the check of a moved config.
pub fn forwarding_files(cfg: &Config) -> Vec<String> {
    let default = section(&cfg.forwarding.rest, None, false);
    let mut files = pumbo_forwarding::files(&cfg.forwarding.mode, &default);
    for (name, p) in &cfg.forwarding_profiles {
        let keys = section(&p.rest, Some(name), false);
        files.extend(pumbo_forwarding::files(&p.mode, &keys));
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A secret file with mode 0600 in its own temporary folder.
    fn secret_file(secret: &str) -> String {
        let dir = std::env::temp_dir().join(format!("pumbo-profile-{}", random()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profile.secret");
        std::fs::write(&path, secret).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        path.display().to_string().replace('\\', "\\\\")
    }

    fn random() -> String {
        let mut bytes = [0u8; 16];
        aws_lc_rs::rand::fill(&mut bytes).unwrap();
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn build(text: &str) -> Result<Forwarding, ModuleError> {
        let cfg = Config::parse(text).unwrap();
        Forwarding::build(&crate::modules::builtin().unwrap(), &cfg)
    }

    #[test]
    fn the_forwarding_section_cannot_name_a_profile_file() {
        let cfg = Config::parse("forwarding:\n  mode: modern\n  \"$profile\": evil\n").unwrap();
        assert_eq!(forwarding_files(&cfg), ["forwarding.secret"]);
    }

    #[test]
    fn a_profile_error_names_the_profile() {
        let typo = "forwarding:\n  mode: none\nforwarding-profiles:\n  test:\n    mode: modren\n";
        let err = build(typo).unwrap_err().to_string();
        assert!(
            err.contains("forwarding-profiles.test") && err.contains("modren"),
            "{err}"
        );
        let short = format!(
            "forwarding:\n  mode: none\nforwarding-profiles:\n  test:\n    secret-file: \"{}\"\n",
            secret_file("short")
        );
        let err = build(&short).unwrap_err().to_string();
        assert!(
            err.contains("forwarding-profiles.test") && err.contains("shorter"),
            "{err}"
        );
    }

    #[test]
    fn profiles_with_one_secret_are_named() {
        let (one, other) = (random(), random());
        let text = |second: &str| {
            format!(
                "forwarding:\n  secret-file: \"{}\"\nforwarding-profiles:\n  test:\n    secret-file: \"{}\"\n",
                secret_file(&one),
                secret_file(second)
            )
        };
        let shared = build(&text(&one)).unwrap().shared_secrets();
        assert_eq!(shared.len(), 1, "{shared:?}");
        assert!(shared[0].contains("default and test"), "{shared:?}");
        assert!(!shared[0].contains(&one), "{shared:?}");
        assert_eq!(
            build(&text(&other)).unwrap().shared_secrets(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn the_moved_config_check_knows_profile_files() {
        let cfg = Config::parse(
            "forwarding:\n  mode: modern\nforwarding-profiles:\n  test:\n    mode: modern\n  \
             partner:\n    secret-env: PARTNER_SECRET\n  plain:\n    mode: none\n",
        )
        .unwrap();
        assert_eq!(
            forwarding_files(&cfg),
            ["forwarding.secret", "forwarding-test.secret"]
        );
    }

    /// A new secret file of a profile is for the servers of that profile.
    #[test]
    fn a_new_secret_file_names_who_needs_it() {
        #[derive(Clone, Default)]
        struct Log(Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Log {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let dir = std::env::temp_dir().join(format!("pumbo-profile-{}", random()));
        let file = dir.join("p.secret");
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!(
            "forwarding:\n  mode: none\nforwarding-profiles:\n  p:\n    secret-file: \"{}\"\n",
            file.display().to_string().replace('\\', "\\\\")
        );
        let log = Log::default();
        let out = log.clone();
        let sub = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || out.clone())
            .finish();
        tracing::subscriber::with_default(sub, || build(&text).unwrap());
        assert!(file.exists());
        let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert!(
            text.contains("put the same secret in every server that uses it"),
            "{text}"
        );
    }
}
