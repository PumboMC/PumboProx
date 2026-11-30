//! Forwarding profiles: the mode a login to each server uses.

use std::collections::BTreeMap;
use std::sync::Arc;

use pumbo_core::engine::{EngineAdapter, EngineRef};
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

/// Why servers of `engine` cannot take `mode`, with the fix; `None`: they
/// can. `local`: the server's address is on the proxy's own machine.
pub fn forwarding_refused(
    server: &str,
    local: bool,
    adapter: &dyn EngineAdapter,
    engine: &EngineRef,
    mode: &str,
) -> Option<String> {
    let takes = adapter.defaults(engine).forwarding;
    if takes.contains(&mode) {
        return None;
    }
    let kind = &engine.name;
    Some(match (takes, local) {
        ([NO_FORWARDING], true) => format!(
            "server {server}: {kind} servers take no {mode} forwarding. Set servers.{server}.forwarding: none and let the server listen on 127.0.0.1 only: it then trusts every connection. A server with a forwarding mod is not {kind} for the proxy: set servers.{server}.engine: generic"
        ),
        ([NO_FORWARDING], false) => format!(
            "server {server}: {kind} servers cannot check who a player is: one can stand behind this proxy only on the proxy's own machine. A server with a forwarding mod is not {kind} for the proxy: set servers.{server}.engine: generic"
        ),
        _ => format!(
            "server {server}: {kind} servers take no {mode} forwarding (they take: {}). Set servers.{server}.forwarding to a profile with one of them",
            takes.join(", ")
        ),
    })
}

/// Whether `address` names the proxy's own machine: `localhost` or a
/// loopback IP address.
pub(super) fn on_this_machine(address: &str) -> bool {
    let host = crate::config::split_host_port(address).map_or("", |(h, _)| h);
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The servers whose engine became known since `old`, or which a reload
/// moved to another mode, and whose engine takes no forwarding of their
/// profile's mode. Servers with an engine in the config are left out:
/// those stop the start.
pub fn forwarding_mismatches(old: &Runtime, new: &Runtime) -> Vec<String> {
    let engines = &new.modules.engines;
    new.backends
        .iter()
        .filter(|b| {
            let declared = new
                .config
                .servers
                .get(&b.name)
                .and_then(|s| s.engine.as_ref());
            let before = old.backends.iter().find(|o| o.name == b.name);
            let mode = |rt: &Runtime| rt.modules.forwarding.of(&b.name).name().to_string();
            let moved = mode(old) != mode(new);
            declared.is_none() && (moved || before.is_none_or(|o| o.engine != b.engine))
        })
        .filter_map(|b| {
            let engine = b.engine.as_ref()?;
            // A bridge may name an engine this build has no adapter for.
            let adapter = engines.adapter(&engine.name).unwrap_or(&engines.plain);
            let local = new.local_addresses_of(&b.name).is_some() || on_this_machine(&b.address);
            let mode = new.modules.forwarding.of(&b.name).name();
            forwarding_refused(&b.name, local, &**adapter, engine, mode)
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

    fn engine(name: &str) -> EngineRef {
        EngineRef {
            name: name.into(),
            version: None,
        }
    }

    #[test]
    fn an_engine_refuses_a_mode_it_does_not_take() {
        #[derive(Debug)]
        struct OnlyModern;
        impl EngineAdapter for OnlyModern {
            fn name(&self) -> &str {
                "stone"
            }
            fn defaults(&self, _: &EngineRef) -> pumbo_core::engine::BackendDefaults {
                pumbo_core::engine::BackendDefaults {
                    signed_chat_cancel: pumbo_core::engine::SignedChatCancel::Kick,
                    chat_session_forwarding: true,
                    forwarding: &["modern"],
                }
            }
        }
        let vanilla = pumbo_engines::plain::vanilla();
        let refused = |local, mode| {
            forwarding_refused("creative", local, &*vanilla, &engine("vanilla"), mode)
        };
        assert_eq!(
            refused(true, "modern").unwrap(),
            "server creative: vanilla servers take no modern forwarding. Set servers.creative.forwarding: none and let the server listen on 127.0.0.1 only: it then trusts every connection. A server with a forwarding mod is not vanilla for the proxy: set servers.creative.engine: generic"
        );
        assert_eq!(
            refused(false, "modern").unwrap(),
            "server creative: vanilla servers cannot check who a player is: one can stand behind this proxy only on the proxy's own machine. A server with a forwarding mod is not vanilla for the proxy: set servers.creative.engine: generic"
        );
        assert_eq!(refused(true, "none"), None);
        let stone = forwarding_refused("creative", true, &OnlyModern, &engine("stone"), "none");
        assert_eq!(
            stone.unwrap(),
            "server creative: stone servers take no none forwarding (they take: modern). Set servers.creative.forwarding to a profile with one of them"
        );
        assert_eq!(
            forwarding_refused("creative", false, &OnlyModern, &engine("stone"), "modern"),
            None
        );
    }

    /// A server whose entry names its engine is on a mode the engine takes.
    #[test]
    fn a_named_engine_must_take_the_servers_mode() {
        let build = |entry: &str| {
            let mut cfg = Config::parse(&format!(
                "forwarding:\n  mode: modern\nservers:\n  creative: {{ address: \"127.0.0.1:25701\"{entry} }}\n"
            ))
            .unwrap();
            cfg.check_only = true;
            crate::modules::build(&crate::modules::builtin().unwrap(), &cfg)
        };
        let err = build(", engine: vanilla").unwrap_err().to_string();
        assert!(
            err.contains(
                "vanilla servers take no modern forwarding. Set servers.creative.forwarding: none"
            ),
            "{err}"
        );
        build(", engine: vanilla, forwarding: none").unwrap();
        let shouted = Config::parse(
            "forwarding:\n  mode: modern\nservers:\n  creative: { address: \"LOCALHOST:25701\", engine: vanilla }\n",
        )
        .map(|mut cfg| {
            cfg.check_only = true;
            crate::modules::build(&crate::modules::builtin().unwrap(), &cfg)
        })
        .unwrap()
        .unwrap_err()
        .to_string();
        assert!(
            shouted.contains("let the server listen on 127.0.0.1 only"),
            "{shouted}"
        );
        build("").unwrap();
        build(", engine: pumpkin").unwrap();
    }

    /// An engine the proxy learns later gives one warning, and the profile
    /// stays.
    #[test]
    fn an_engine_found_later_only_warns() {
        let runtime_at = |address: &str, extra: &str| {
            let mut cfg = Config::parse(&format!(
                "forwarding:\n  mode: modern\nservers:\n  lobby: {{ address: \"{address}\"{extra} }}\n"
            ))
            .unwrap();
            cfg.check_only = true;
            crate::server::Runtime::build(cfg).unwrap()
        };
        let runtime = || runtime_at("127.0.0.1:25701", "");
        let (old, mut new) = (runtime(), runtime());
        new.backends[0].engine = Some(engine("vanilla"));
        let lines = forwarding_mismatches(&old, &new);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].starts_with("server lobby: vanilla servers take no modern"),
            "{lines:?}"
        );
        assert_eq!(forwarding_mismatches(&new, &new), Vec::<String>::new());
        let mut odd = runtime();
        odd.backends[0].engine = Some(engine("stone"));
        assert_eq!(forwarding_mismatches(&old, &odd), Vec::<String>::new());
        let mode = |rt: &Runtime| rt.modules.forwarding.of("lobby").name().to_string();
        assert_eq!(mode(&old), mode(&new));
        // A reload that moves a known vanilla server off `none` says so.
        let mut was_none = runtime_at("127.0.0.1:25701", ", forwarding: none");
        was_none.backends[0].engine = Some(engine("vanilla"));
        let moved = forwarding_mismatches(&was_none, &new);
        assert_eq!(moved.len(), 1, "{moved:?}");
        // `localhost` is this machine, in any letter case.
        for address in ["localhost:25701", "LOCALHOST:25701"] {
            let named = runtime_at(address, "");
            let mut known = runtime_at(address, "");
            known.backends[0].engine = Some(engine("vanilla"));
            let lines = forwarding_mismatches(&named, &known);
            let local = "server lobby: vanilla servers take no modern forwarding. Set";
            assert!(lines.len() == 1 && lines[0].starts_with(local), "{lines:?}");
        }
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
