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
/// The built-in profile without forwarding.
pub const NO_FORWARDING: &str = pumbo_forwarding::none::NAME;

/// The forwarding profiles and the mode of every server.
#[derive(Debug, Clone)]
pub struct Forwarding {
    default: Arc<dyn ForwardingMode>,
    /// `forwarding-profiles`, and `none` when a server names it.
    named: BTreeMap<String, Arc<dyn ForwardingMode>>,
    /// The servers that name a profile: its name and its mode.
    servers: BTreeMap<String, (String, Arc<dyn ForwardingMode>)>,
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
        let mut servers = BTreeMap::new();
        for (server, s) in &cfg.servers {
            let Some(p) = s.forwarding.as_deref().filter(|p| *p != DEFAULT_PROFILE) else {
                continue;
            };
            // Built only for a network that uses it.
            if p == NO_FORWARDING && !named.contains_key(p) {
                let none = reg
                    .forwarding
                    .get(NO_FORWARDING)
                    .and_then(|factory| factory(&ModuleConfig::new()))
                    .map_err(|e| ModuleError::Config {
                        name: format!("servers.{server}.forwarding"),
                        message: e.to_string(),
                    })?;
                named.insert(NO_FORWARDING.to_string(), none);
            }
            // Checked by `Config::validate` too; a config built without it
            // must not end with another profile.
            let Some(mode) = named.get(p) else {
                return Err(ModuleError::Config {
                    name: "forwarding".into(),
                    message: format!("server {server} names the unknown forwarding profile {p}"),
                });
            };
            servers.insert(server.clone(), (p.to_string(), mode.clone()));
        }
        Ok(Self {
            default,
            named,
            servers,
        })
    }

    /// The mode a login to `server` uses.
    pub fn of(&self, server: &str) -> &Arc<dyn ForwardingMode> {
        self.servers
            .get(server)
            .map_or(&self.default, |(_, mode)| mode)
    }

    /// The name of `server`'s profile.
    pub fn profile_of(&self, server: &str) -> &str {
        self.servers
            .get(server)
            .map_or(DEFAULT_PROFILE, |(name, _)| name.as_str())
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
/// line per other profile with its servers. Never a secret.
pub fn forwarding_lines(rt: &Runtime) -> Vec<String> {
    let f = &rt.modules.forwarding;
    let mut lines = vec![format!("forwarding: {}", f.default_profile().name())];
    for (name, mode) in f.named() {
        let unchecked = if mode.requires_local_backend() {
            ", the server does not check players"
        } else {
            ""
        };
        let users: Vec<&str> = f
            .servers
            .iter()
            .filter(|(_, (profile, _))| profile == name)
            .map(|(server, _)| server.as_str())
            .collect();
        let users = if users.is_empty() {
            "no server uses it".to_string()
        } else {
            format!("servers: {}", users.join(", "))
        };
        lines.push(format!(
            "forwarding profile {name}: {}{unchecked} ({users})",
            mode.name()
        ));
    }
    lines
}

/// The servers a reload moved to another profile or mode.
pub fn forwarding_changes(old: &Runtime, new: &Runtime) -> Vec<String> {
    let (was, is) = (&old.modules.forwarding, &new.modules.forwarding);
    let shown = |f: &Forwarding, server: &str| {
        format!("{} ({})", f.profile_of(server), f.of(server).name())
    };
    new.config
        .servers
        .keys()
        .filter(|server| old.config.servers.contains_key(*server))
        .filter_map(|server| {
            let (from, to) = (shown(was, server), shown(is, server));
            (from != to).then(|| {
                format!(
                    "server {server}: forwarding changed from {from} to {to}; players on it stay, new logins use {}. Its own config has to match.",
                    is.profile_of(server)
                )
            })
        })
        .collect()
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

    /// A config that skipped `Config::validate` cannot name a profile that
    /// is not there.
    #[test]
    fn a_server_with_an_unknown_profile_is_refused() {
        let mut cfg = Config::parse(
            "forwarding:\n  mode: none\nservers:\n  lobby: { address: \"127.0.0.1:25701\" }\n",
        )
        .unwrap();
        if let Some(lobby) = cfg.servers.get_mut("lobby") {
            lobby.forwarding = Some("tset".into());
        }
        let err = Forwarding::build(&crate::modules::builtin().unwrap(), &cfg).unwrap_err();
        let err = err.to_string();
        assert!(
            err.contains("names the unknown forwarding profile tset"),
            "{err}"
        );
    }

    #[test]
    fn a_server_name_in_another_case_gets_the_default() {
        let text = format!(
            "forwarding:\n  mode: none\nforwarding-profiles:\n  second:\n    secret-file: \"{}\"\n\
             servers:\n  lobby: {{ address: \"127.0.0.1:25701\", forwarding: second }}\n",
            secret_file(&random())
        );
        let f = build(&text).unwrap();
        assert_eq!(f.of("lobby").name(), "modern");
        assert_eq!(f.profile_of("lobby"), "second");
        for other in ["LOBBY", "nowhere"] {
            assert_eq!(f.of(other).name(), "none", "{other}");
            assert_eq!(f.profile_of(other), DEFAULT_PROFILE, "{other}");
        }
    }

    #[test]
    fn none_is_built_only_when_a_server_names_it() {
        let mut reg = crate::modules::builtin().unwrap();
        reg.forwarding = ModuleRegistry::new().forwarding;
        reg.forwarding
            .register(
                pumbo_forwarding::modern::NAME,
                pumbo_forwarding::modern::factory,
            )
            .unwrap();
        let config = |extra: &str| {
            let mut cfg = Config::parse(&format!(
                "forwarding:\n  mode: modern\nservers:\n  c: {{ address: \"127.0.0.1:25701\"{extra} }}\n"
            ))
            .unwrap();
            cfg.check_only = true;
            cfg
        };
        Forwarding::build(&reg, &config("")).unwrap();
        let err = Forwarding::build(&reg, &config(", forwarding: none")).unwrap_err();
        assert!(err.to_string().contains("servers.c.forwarding"), "{err}");
    }

    #[test]
    fn a_reload_names_the_servers_that_changed_profile() {
        let runtime = |default: &str, lobby: &str, more: &str| {
            let mut cfg = Config::parse(&format!(
                "forwarding:\n  mode: {default}\nforwarding-profiles:\n  second:\n    mode: none\n\
                 servers:\n  lobby: {{ address: \"127.0.0.1:25701\"{lobby} }}\n{more}"
            ))
            .unwrap();
            cfg.check_only = true;
            crate::server::Runtime::build(cfg).unwrap()
        };
        let before = runtime("modern", "", "");
        let moved = runtime("modern", ", forwarding: second", "");
        assert_eq!(
            forwarding_changes(&before, &moved),
            [
                "server lobby: forwarding changed from default (modern) to second (none); players on it stay, new logins use second. Its own config has to match."
            ]
        );
        let other_mode = runtime("none", "", "");
        let lines = forwarding_changes(&before, &other_mode);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("from default (modern) to default (none)"),
            "{lines:?}"
        );
        assert_eq!(forwarding_changes(&before, &before), Vec::<String>::new());
        // A server that comes or goes has nothing to compare.
        let new_one = "  extra: { address: \"127.0.0.1:25702\", forwarding: second }\n";
        let grown = runtime("modern", "", new_one);
        assert_eq!(forwarding_changes(&before, &grown), Vec::<String>::new());
        assert_eq!(forwarding_changes(&grown, &before), Vec::<String>::new());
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
