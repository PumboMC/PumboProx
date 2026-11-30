use pumbo_core::engine::EngineRef;
use pumbo_prox::config::{Config, ServerProtocol};
use pumbo_prox::modules;
use pumbo_prox::server::Runtime;

const SAMPLE: &str = r#"
listener:
  - bind: "127.0.0.1:0"

forwarding:
  mode: none

servers:
  lobby: { address: "127.0.0.1:25570", protocol: 777 }

routing:
  selector: try
  try: [lobby]

translation:
  chain: [passthrough]
"#;

#[test]
fn modules_from_config() {
    let cfg = Config::parse(SAMPLE).unwrap();
    let reg = modules::builtin().unwrap();
    let m = modules::build(&reg, &cfg).unwrap();
    assert_eq!(m.forwarding.default_profile().name(), "none");
    assert_eq!(m.selector.name(), "try");
    let names: Vec<_> = m.translators.iter().map(|t| t.name().to_string()).collect();
    assert_eq!(names, ["passthrough"]);
}

#[test]
fn unknown_module_is_an_error() {
    let cfg = Config::parse(&SAMPLE.replace("mode: none", "mode: shared-token")).unwrap();
    let reg = modules::builtin().unwrap();
    let err = modules::build(&reg, &cfg).unwrap_err().to_string();
    assert!(err.contains("shared-token"), "{err}");
    assert!(err.contains("modern"), "{err}");
}

#[tokio::test]
async fn listener_from_config() {
    let cfg = Config::parse(SAMPLE).unwrap();
    let reg = modules::builtin().unwrap();
    let l = cfg.listener.first().unwrap();
    let factory = reg.listeners.get(&l.transport).unwrap();
    let listener = factory(&modules::listener_config(l)).await.unwrap();
    assert!(listener.local_addr().port() != 0);
}

#[test]
fn e4_sections_are_checked() {
    let ok = format!(
        "{SAMPLE}\nforced-hosts:\n  mc.example.org: [lobby]\ncommands:\n  operators: [069a79f4-44e9-4726-a5be-fca90e38aaf5]\n\
         messaging-channel:\n  subchannels: [Connect]\nswitching:\n  resource-packs-on-switch: keep\n"
    );
    Config::parse(&ok).unwrap();
    for (bad, why) in [
        (
            // Without servers from the proxy, every name must be in `servers`.
            "managed-servers:\n  enabled: false\nforced-hosts:\n  mc.example.org: [nowhere]\n",
            "unknown server nowhere",
        ),
        ("commands:\n  operators: [Notch]\n", "not a UUID"),
        (
            "messaging-channel:\n  subchannels: [KickPlayer]\n",
            "unknown subchannel KickPlayer",
        ),
    ] {
        let err = Config::parse(&format!("{SAMPLE}\n{bad}"))
            .unwrap_err()
            .to_string();
        assert!(err.contains(why), "{err}");
    }
    let per_server = SAMPLE.replace(
        "protocol: 777 }",
        "protocol: 777, chat-session-forwarding: false, signed-chat-cancel: kick }",
    );
    let cfg = Config::parse(&per_server).unwrap();
    let lobby = &cfg.servers["lobby"];
    assert_eq!(lobby.chat_session_forwarding, Some(false));
    assert_eq!(
        lobby.signed_chat_cancel,
        Some(pumbo_prox::config::SignedChatCancel::Kick)
    );
    // Left out or empty: the server's engine decides.
    let plain = &Config::parse(SAMPLE).unwrap().servers["lobby"];
    let empty = SAMPLE.replace(
        "protocol: 777 }",
        "protocol: 777, chat-session-forwarding: ~, signed-chat-cancel: ~ }",
    );
    let empty = &Config::parse(&empty).unwrap().servers["lobby"];
    for s in [plain, empty] {
        assert_eq!(s.chat_session_forwarding, None);
        assert_eq!(s.signed_chat_cancel, None);
    }
}

#[test]
fn server_names_differing_by_case_are_rejected() {
    let two = SAMPLE.replace(
        "  lobby: { address: \"127.0.0.1:25570\", protocol: 777 }",
        "  lobby: { address: \"127.0.0.1:25570\", protocol: 777 }\n  Lobby: { address: \"127.0.0.1:25571\", protocol: 777 }",
    );
    assert_ne!(two, SAMPLE);
    let err = Config::parse(&two).unwrap_err().to_string();
    assert!(err.contains("Lobby") && err.contains("lobby"), "{err}");
}

#[test]
fn yaml_errors_name_the_line() {
    // `try` indented less than `selector`: not valid YAML.
    let bad = SAMPLE.replace("  try: [lobby]", " try: [lobby]");
    let err = Config::parse(&bad).unwrap_err().to_string();
    assert!(err.contains("line 13"), "{err}");
    // A value of the wrong type names its line too.
    let err = Config::parse(&SAMPLE.replace("protocol: 777", "protocol: many"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("line 9"), "{err}");
    // YAML 1.2: `yes` is not a boolean.
    let err = Config::parse(&format!(
        "{SAMPLE}
login:
  encrypt-offline: yes
"
    ))
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("encrypt-offline") || err.contains("bool"),
        "{err}"
    );
}

#[test]
fn the_default_file_is_valid() {
    let cfg = Config::parse(pumbo_prox::config::DEFAULT_FILE).unwrap();
    assert_eq!(cfg.listener[0].bind, "0.0.0.0:25565");
    assert!(cfg.servers.is_empty() && cfg.try_order().is_empty());
    assert!(cfg.managed_servers.enabled && cfg.managed_servers.download_from_game);
    assert_eq!(cfg.forwarding.mode, "modern");
    assert!(cfg.pumbox.enabled);
    assert!(cfg.commands.operators.is_empty());
    assert_eq!(
        cfg.login.online_mode,
        Some(pumbo_prox::config::OnlineMode::Always)
    );
    let host = pumbo_host::HostConfig::parse(pumbo_prox::config::DEFAULT_FILE).unwrap();
    assert_eq!(host.plugins.dir, std::path::Path::new("plugins"));
    // A server named in routing.try before the proxy made it: accepted.
    let ahead = format!(
        "{}routing:\n  try: [lobby]\n",
        pumbo_prox::config::DEFAULT_FILE
    );
    assert_eq!(Config::parse(&ahead).unwrap().try_order(), ["lobby"]);
}

/// The config of a fresh install turns PumboBridge on, on loopback, so the
/// servers the proxy creates get ranks from it without any change.
#[test]
fn fresh_network_has_bridge_enabled() {
    let cfg = Config::parse(pumbo_prox::config::DEFAULT_FILE).unwrap();
    assert!(cfg.bridge.enabled);
    assert_eq!(cfg.bridge.listen, "127.0.0.1:25578");
    assert_eq!(cfg.bridge.key_file, "bridge.key");
}

/// Logins in flight keep their permits through a reload, and a smaller
/// limit stays a hard one: the pools are resized, not replaced.
#[tokio::test]
async fn reload_resizes_the_login_limits() {
    use std::time::Duration;
    let path = std::env::temp_dir().join(format!("pumbo-limits-{}.yml", std::process::id()));
    let write = |pending: usize, auth: usize| {
        let text = format!(
            "{SAMPLE}\nlimits:\n  max-pending-logins: {pending}\n  max-concurrent-has-joined: {auth}\n"
        );
        std::fs::write(&path, &text).unwrap();
        text
    };
    let text = write(10, 4);
    let proxy =
        pumbo_prox::server::Proxy::new(Config::parse(&text).unwrap(), Some(path.clone())).unwrap();
    let held = proxy.pending.clone().try_acquire_many_owned(8).unwrap();
    write(5, 2);
    proxy.reload().unwrap();
    assert_eq!(proxy.auth_slots.available_permits(), 2);
    assert_eq!(proxy.pending.available_permits(), 0);
    drop(held);
    // Three of the eight returned permits go to the smaller limit.
    for _ in 0..50 {
        if proxy.pending.available_permits() == 5 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(proxy.pending.available_permits(), 5);
    write(20, 8);
    proxy.reload().unwrap();
    assert_eq!(proxy.pending.available_permits(), 20);
    assert_eq!(proxy.auth_slots.available_permits(), 8);
    let _ = std::fs::remove_file(&path);
}

/// Forwarding answers and bridge frames are not encrypted: a public server
/// or bridge address needs `allow-public`.
#[test]
fn public_servers_and_bridge_need_allow_public() {
    let with = |extra: &str| Config::parse(&format!("{SAMPLE}\n{extra}"));
    let server = |lobby: &str| {
        Config::parse(&SAMPLE.replace(r#"{ address: "127.0.0.1:25570", protocol: 777 }"#, lobby))
    };
    for private in [
        "10.0.0.5:25566",
        "100.64.1.2:25566",
        "[fd00::5]:25566",
        "localhost:25566",
    ] {
        let cfg = server(&format!("{{ address: \"{private}\" }}")).unwrap();
        assert!(cfg.check_backend_names().unwrap().is_empty(), "{private}");
    }
    let err = server(r#"{ address: "203.0.113.5:25566" }"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("servers.lobby.allow-public: true"), "{err}");
    server(r#"{ address: "203.0.113.5:25566", allow-public: true }"#).unwrap();

    let err = with("bridge:\n  listen: \"0.0.0.0:25578\"\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("every interface"), "{err}");
    assert!(err.contains("bridge.allow-public: true"), "{err}");
    let err = with("bridge:\n  listen: \"[::]:25578\"\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("every interface"), "{err}");
    with("bridge:\n  listen: \"0.0.0.0:25578\"\n  allow-public: true\n").unwrap();
    with("bridge:\n  listen: \"192.168.1.2:25578\"\n").unwrap();
    with("bridge:\n  enabled: false\n  listen: \"0.0.0.0:25578\"\n").unwrap();
}

/// A server name that does not resolve now is a warning, not a refusal (a
/// container of the same network may start after the proxy).
#[test]
fn unresolved_server_names_only_warn() {
    let cfg =
        Config::parse(&SAMPLE.replace("127.0.0.1:25570", "pumbo-nowhere.invalid:25566")).unwrap();
    let warnings = cfg.check_backend_names().unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("does not resolve"), "{warnings:?}");
}

#[test]
fn proxy_protocol_modes_and_wide_ranges() {
    use pumbo_prox::config::ProxyProtocol;
    let listener = |mode: &str, cidr: &str| {
        Config::parse(&SAMPLE.replace(
            "  - bind: \"127.0.0.1:0\"\n",
            &format!("  - bind: \"127.0.0.1:0\"\n    proxy-protocol: {mode}\n    trusted-proxies: [\"{cidr}\"]\n"),
        ))
    };
    for (mode, want) in [
        ("true", ProxyProtocol::Required),
        ("required", ProxyProtocol::Required),
        ("optional", ProxyProtocol::Optional),
        ("false", ProxyProtocol::Off),
    ] {
        let cfg = listener(mode, "10.0.0.0/8").unwrap();
        assert_eq!(cfg.listener[0].proxy_protocol, want, "{mode}");
    }
    let err = listener("sometimes", "10.0.0.0/8").unwrap_err().to_string();
    assert!(err.contains("\"optional\""), "{err}");
    for wide in ["0.0.0.0/0", "::/0", "2000::/3"] {
        let err = listener("true", wide).unwrap_err().to_string();
        assert!(err.contains(&format!("trusted-proxies {wide}")), "{err}");
        assert!(err.contains("allow-any-proxy: true"), "{err}");
    }
    listener("true", "2400:cb00::/29").unwrap();
    listener("optional", "fd00::/8").unwrap();
    // Not read without proxy-protocol.
    listener("false", "0.0.0.0/0").unwrap();
    Config::parse(&SAMPLE.replace(
        "  - bind: \"127.0.0.1:0\"\n",
        "  - bind: \"127.0.0.1:0\"\n    proxy-protocol: true\n    trusted-proxies: [0.0.0.0/0]\n    allow-any-proxy: true\n",
    ))
    .unwrap();
}

/// Both gate timeouts default to two minutes; a gate allowed longer than
/// the virtual world's limit gets a warning at start.
#[test]
fn gate_timeouts_default_and_warn() {
    use pumbo_prox::commands::gate_timeout_warnings;
    let cfg = Config::parse(SAMPLE).unwrap();
    let host = pumbo_host::HostConfig::parse(SAMPLE).unwrap();
    assert_eq!(cfg.virtual_world.gate_timeout_ms, 120_000);
    assert_eq!(host.plugins.gate_timeout_ms, 120_000);
    assert!(gate_timeout_warnings(&host, cfg.virtual_world.gate_timeout_ms).is_empty());
    let host = pumbo_host::HostConfig::parse(&format!(
        "{SAMPLE}\nplugins:\n  gate-timeouts: {{ auth: 300000, filter: 30000 }}\n"
    ))
    .unwrap();
    let w = gate_timeout_warnings(&host, 120_000);
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].starts_with("plugins.gate-timeouts.auth (300000)"),
        "{w:?}"
    );
}

#[test]
fn unknown_keys_are_named_with_their_line() {
    let notes = |text: &str| Config::parse_checked(text).unwrap().1.unknown;
    assert_eq!(notes(pumbo_prox::config::DEFAULT_FILE), []);
    assert_eq!(notes(SAMPLE), []);
    let typo = format!("{SAMPLE}limits:\n  max-player: 10\n");
    let line = typo.lines().count();
    assert_eq!(
        notes(&typo),
        [(
            Some(line),
            "unknown key limits.max-player (did you mean max-players?); it is ignored".into()
        )]
    );
    let top = notes(&format!(
        "{SAMPLE}limts:\n  max-players: 10\nconfig-flag: 2\n"
    ));
    assert_eq!(top.len(), 2, "{top:?}");
    assert!(top[0].1.contains("limts (did you mean limits?)"), "{top:?}");
    assert!(top[1].1.starts_with("unknown key config-flag;"), "{top:?}");
    // Keys of other readers, and maps whose keys the owner names, are known.
    let fine = format!(
        "{SAMPLE}plugins:\n  dir: plugins\n  memory-mb: 64\n  pumbo-perms:\n    servers: [lobby]\n\
         style:\n  gold: \"<gold>\"\nforced-hosts:\n  play.example.org: [lobby]\n\
         permissions:\n  file: permissions.yml\nserver-group:\n  - name: all\n    servers: [lobby]\n\
         managed-servers:\n  templates:\n    small:\n      version: latest\n"
    );
    assert_eq!(notes(&fine), []);
    let nested = SAMPLE
        .replace("mode: none", "mode: modern\n  secret-fil: x")
        .replace("protocol: 777 }", "protocol: 777, alow-public: true }")
        .replace(
            "  - bind: \"127.0.0.1:0\"",
            "  - bind: \"127.0.0.1:0\"\n    proxy-protocl: true",
        );
    let found: Vec<String> = notes(&nested).into_iter().map(|(_, m)| m).collect();
    assert_eq!(
        found,
        [
            "unknown key listener[0].proxy-protocl (did you mean proxy-protocol?); it is ignored",
            "unknown key forwarding.secret-fil (did you mean secret-file?); it is ignored",
            "unknown key servers.lobby.alow-public (did you mean allow-public?); it is ignored",
        ]
    );
}

/// `default` and `none` are taken, and a profile name goes into a file name.
#[test]
fn reserved_and_bad_profile_names_are_refused() {
    let with =
        |name: &str| format!("{SAMPLE}forwarding-profiles:\n  \"{name}\":\n    mode: modern\n");
    let long = "x".repeat(33);
    for (name, why) in [
        (
            "default",
            "the forwarding section is the profile default; pick another name",
        ),
        ("none", "the profile none is built in; pick another name"),
        (
            "../x",
            "a profile name has lower-case letters, digits and - (at most 32)",
        ),
        (
            "Test",
            "a profile name has lower-case letters, digits and - (at most 32)",
        ),
        (
            &long,
            "a profile name has lower-case letters, digits and - (at most 32)",
        ),
    ] {
        let text = with(name);
        let err = Config::parse(&text).unwrap_err().in_file("pumboprox.yml");
        let line = text.lines().count() - 1;
        let want = format!("pumboprox.yml line {line}: forwarding-profiles.{name}: {why}");
        assert_eq!(err, want);
    }
    Config::parse(&with("eu-1")).unwrap();
}

/// A server names a profile that exists, in its letter case; `~` is the
/// default profile.
#[test]
fn a_server_with_an_unknown_profile_is_refused() {
    let with = |profile: &str| {
        let entry = format!("{{ address: \"127.0.0.1:25570\", forwarding: {profile} }}");
        let text = SAMPLE.replace(r#"{ address: "127.0.0.1:25570", protocol: 777 }"#, &entry);
        format!("{text}forwarding-profiles:\n  test:\n    mode: none\n")
    };
    for bad in ["tset", "None", "Default"] {
        let text = with(bad);
        let err = Config::parse(&text).unwrap_err().in_file("pumboprox.yml");
        let line = text.lines().position(|l| l.contains("lobby:")).unwrap() + 1;
        let want = format!(
            "pumboprox.yml line {line}: server lobby: unknown forwarding profile {bad} (known: default, none, test)"
        );
        assert_eq!(err, want);
    }
    let cfg = Config::parse(&with("~")).unwrap();
    assert_eq!(cfg.servers["lobby"].forwarding, None);
}

#[test]
fn an_unknown_key_in_a_profile_is_named() {
    let text = format!("{SAMPLE}forwarding-profiles:\n  test:\n    secret-fil: x\n");
    let unknown: Vec<String> = Config::parse_checked(&text)
        .unwrap()
        .1
        .unknown
        .into_iter()
        .map(|(_, m)| m)
        .collect();
    assert_eq!(
        unknown,
        [
            "unknown key forwarding-profiles.test.secret-fil (did you mean secret-file?); it is ignored"
        ]
    );
}

#[test]
fn bad_values_name_their_line() {
    let text = format!("{SAMPLE}commands:\n  operators: [Notch]\n");
    let err = Config::parse(&text).unwrap_err();
    assert_eq!(
        err.in_file("pumboprox.yml"),
        format!(
            "pumboprox.yml line {}: commands.operators: Notch is not a UUID",
            text.lines().count()
        )
    );
}

#[test]
fn the_old_name_of_the_messaging_channel_still_works() {
    let old = format!("{SAMPLE}bungeecord-channel:\n  subchannels: [Connect]\n");
    let (cfg, remarks) = Config::parse_checked(&old).unwrap();
    assert_eq!(cfg.messaging_channel.subchannels, ["Connect"]);
    assert_eq!(remarks.unknown, []);
    let line = old.lines().count() - 1;
    assert_eq!(
        remarks.warnings,
        [(
            Some(line),
            "bungeecord-channel is now messaging-channel; it still works, and `pumboprox migrate-config` renames it in the file".into()
        )]
    );
    // Its values are checked under the new name.
    let bad = old.replace("[Connect]", "[KickPlayer]");
    assert!(
        Config::parse(&bad)
            .unwrap_err()
            .to_string()
            .contains("messaging-channel: unknown subchannel KickPlayer")
    );
    // Both: the new one wins, never a refusal.
    let both = format!("{old}messaging-channel:\n  subchannels: [IP]\n");
    let (cfg, remarks) = Config::parse_checked(&both).unwrap();
    assert_eq!(cfg.messaging_channel.subchannels, ["IP"]);
    assert!(
        remarks.warnings[0]
            .1
            .contains("is ignored because messaging-channel is set")
    );
    // A file from a newer version.
    let (_, remarks) = Config::parse_checked(&format!("config-version: 3\n{SAMPLE}")).unwrap();
    assert_eq!(remarks.warnings[0].0, Some(1));
    assert!(
        remarks.warnings[0]
            .1
            .starts_with("config-version 3 is newer")
    );
}

/// The first-start file with every "# key: value" line uncommented.
fn uncommented(text: &str) -> String {
    text.lines()
        .map(|l| {
            let lead = &l[..l.len() - l.trim_start().len()];
            let Some(body) = l.trim_start().strip_prefix("# ") else {
                return l.to_string();
            };
            let t = body.trim_start();
            let key = t.split(':').next().unwrap_or_default();
            let setting = key.starts_with(|c: char| c.is_ascii_lowercase())
                && key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
                && t[key.len()..]
                    .strip_prefix(':')
                    .is_some_and(|r| r.is_empty() || r.starts_with(' '));
            if setting {
                format!("{lead}{body}")
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_first_start_file_explains_more_and_changes_nothing() {
    use pumbo_prox::config::DEFAULT_FILE;
    let short = include_str!("data/short-default-config.yml");
    let (cfg, remarks) = Config::parse_checked(DEFAULT_FILE).unwrap();
    assert_eq!(remarks.unknown, []);
    assert_eq!(remarks.warnings, []);
    assert_eq!(
        format!("{cfg:?}"),
        format!("{:?}", Config::parse(short).unwrap())
    );
    // No version line: a new install can still go back to an older release.
    assert!(!DEFAULT_FILE.contains("config-version"));
    // Every commented setting is a real key.
    let all = uncommented(DEFAULT_FILE);
    assert!(all.contains("\nlimits:\n  max-players: 0\n"), "{all}");
    let (_, remarks) = Config::parse_checked(&all).unwrap();
    assert_eq!(remarks.unknown, []);
    pumbo_host::HostConfig::parse(&all).unwrap();
}

#[test]
fn getting_started_shows_the_first_start_file() {
    let page = include_str!("../../../docs/getting-started.md");
    let from = page.find("## The config").unwrap();
    let block = page[from..].split("```yaml\n").nth(1).unwrap();
    let block = &block[..block.find("```\n").unwrap()];
    assert_eq!(block, pumbo_prox::config::DEFAULT_FILE);
}

/// Metrics on an address other hosts reach only with
/// `metrics-allow-remote`; loopback works as before.
#[test]
fn remote_metrics_need_allow_remote() {
    let logging = |extra: &str| Config::parse(&format!("{SAMPLE}\nlogging:\n{extra}"));
    let cfg = logging("  metrics-bind: \"127.0.0.1:9100\"\n").unwrap();
    assert!(!cfg.logging.metrics_allow_remote);
    assert!(cfg.logging.metrics_token_file.is_empty());
    let err = logging("  metrics-bind: \"0.0.0.0:9100\"\n")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("logging.metrics-bind 0.0.0.0:9100 is not a loopback address")
            && err.contains("logging.metrics-allow-remote: true"),
        "{err}"
    );
    let cfg = logging(
        "  metrics-bind: \"0.0.0.0:9100\"\n  metrics-allow-remote: true\n  metrics-token-file: metrics.token\n",
    )
    .unwrap();
    assert_eq!(cfg.logging.metrics_token_file, "metrics.token");
    let err = logging("  metrics-bind: \"localhost\"\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("must be an address with a port"), "{err}");
}

/// A plugin host section that does not parse fails `reload` with the name of
/// the config file, and the old config stays.
#[tokio::test]
async fn a_bad_host_section_fails_reload_with_the_file_name() {
    let path = std::env::temp_dir().join(format!("pumbo-bad-host-{}.yml", std::process::id()));
    std::fs::write(&path, SAMPLE).unwrap();
    let proxy =
        pumbo_prox::server::Proxy::new(Config::parse(SAMPLE).unwrap(), Some(path.clone())).unwrap();
    let bad = format!("{SAMPLE}plugins:\n  memory-mb: lots\n");
    std::fs::write(&path, &bad).unwrap();
    let error = pumbo_host::HostConfig::parse(&bad).unwrap_err();
    assert_eq!(
        proxy.reload().unwrap_err(),
        format!("{}: {error}", path.display())
    );
    let _ = std::fs::remove_file(&path);
}

/// Unknown keys of the plugin host's sections are named like the proxy's.
#[test]
fn host_sections_name_unknown_keys() {
    let text = format!(
        "{SAMPLE}services:\n  max-dept: 4\nserver-group:\n  - name: all\n    servers: [lobby]\n    server: x\n"
    );
    pumbo_host::HostConfig::parse(&text).unwrap();
    let found: Vec<String> = Config::parse_checked(&text)
        .unwrap()
        .1
        .unknown
        .into_iter()
        .map(|(_, m)| m)
        .collect();
    assert_eq!(
        found,
        [
            "unknown key services.max-dept (did you mean max-depth?); it is ignored",
            "unknown key server-group[0].server (did you mean servers?); it is ignored",
        ]
    );
}

/// A number where a setting is text is read as that text, in the proxy's
/// and the plugin host's sections alike.
#[test]
fn numbers_load_where_text_is_expected() {
    let text = format!("{SAMPLE}status:\n  motd: 2024\nplaceholders:\n  aliases: {{ rank: 5 }}\n");
    assert_eq!(Config::parse(&text).unwrap().status.motd, "2024");
    let host = pumbo_host::HostConfig::parse(&text).unwrap();
    assert_eq!(host.placeholders.aliases["rank"], "5");
}

/// The config loader gives the plugin host its sections from the one read
/// of the file; an error in them is left for the host to report.
#[test]
fn the_loader_gives_the_host_its_sections() {
    let path = std::env::temp_dir().join(format!("pumbo-loader-host-{}.yml", std::process::id()));
    std::fs::write(&path, format!("{SAMPLE}plugins:\n  dir: p\n")).unwrap();
    let loaded = pumbo_prox::config::load(&path).unwrap();
    assert_eq!(loaded.host.unwrap().plugins.dir, std::path::Path::new("p"));
    let bad = format!("{SAMPLE}plugins:\n  memory-mb: lots\n");
    std::fs::write(&path, &bad).unwrap();
    let loaded = pumbo_prox::config::load(&path).unwrap();
    assert!(loaded.config.servers.contains_key("lobby"));
    assert_eq!(
        loaded.host.unwrap_err(),
        pumbo_host::HostConfig::parse(&bad).unwrap_err()
    );
    let _ = std::fs::remove_file(&path);
}

/// A typo of a section the file does not have still gets the closest name.
#[test]
fn a_typo_of_a_section_the_file_lacks_gets_a_hint() {
    let text = format!("{SAMPLE}brige:\n  enabled: false\n");
    let line = text.lines().count() - 1;
    assert_eq!(
        Config::parse_checked(&text).unwrap().1.unknown,
        [(
            Some(line),
            "unknown key brige (did you mean bridge?); it is ignored".to_string()
        )]
    );
}

/// The lobby's `protocol` with `entry` in place of `, protocol: 777`.
fn lobby_protocol(entry: &str) -> Result<ServerProtocol, String> {
    let text = SAMPLE.replace(", protocol: 777 }", &format!("{entry} }}"));
    let cfg = Config::parse(&text).map_err(|e| e.to_string())?;
    let lobby = cfg.servers.get("lobby").ok_or("no lobby")?;
    Ok(lobby.protocol)
}

#[test]
fn a_protocol_entry_takes_auto_any_numbers_and_releases() {
    use ServerProtocol::{Any, Auto, Fixed};
    for (entry, want) in [
        ("", Auto),
        (", protocol: ~", Auto),
        (", protocol: auto", Auto),
        (", protocol: AUTO", Auto),
        (", protocol: any", Any),
        (", protocol: 776", Fixed(776)),
        (", protocol: \"776\"", Fixed(776)),
        (", protocol: \"26.2\"", Fixed(776)),
        (", protocol: \"1.21.1\"", Fixed(767)),
    ] {
        assert_eq!(lobby_protocol(entry), Ok(want), "{entry}");
    }
}

#[test]
fn an_unknown_release_or_a_float_is_refused() {
    let err = lobby_protocol(", protocol: \"27.9\"").unwrap_err();
    let want = "protocol \"27.9\" is not auto, any, a protocol number or a release this build knows (1.21 to 26.3)";
    assert!(err.contains(want), "{err}");
    let err = lobby_protocol(", protocol: 1.20").unwrap_err();
    assert!(
        err.contains("write the release in quotes: protocol: \"26.3\""),
        "{err}"
    );
    for number in ["0", "-1"] {
        let err = lobby_protocol(&format!(", protocol: {number}")).unwrap_err();
        assert!(
            err.contains(&format!("protocol {number} is no protocol number")),
            "{err}"
        );
    }
}

#[test]
fn a_number_the_build_does_not_know_is_a_warning() {
    let text = SAMPLE.replace("protocol: 777", "protocol: 7777");
    let (cfg, remarks) = Config::parse_checked(&text).unwrap();
    assert_eq!(
        cfg.servers.get("lobby").unwrap().protocol,
        ServerProtocol::Fixed(7777)
    );
    let line = text.lines().position(|l| l.contains("7777")).map(|i| i + 1);
    let want =
        "server lobby: protocol 7777 is no version this build knows, so no client reaches it";
    assert_eq!(remarks.warnings, [(line, want.to_string())]);
}

/// The lobby's `engine` with `entry` after its `protocol`.
fn lobby_engine(entry: &str) -> Result<Option<EngineRef>, String> {
    let text = SAMPLE.replace("protocol: 777 }", &format!("protocol: 777{entry} }}"));
    let cfg = Config::parse(&text).map_err(|e| e.to_string())?;
    let lobby = cfg.servers.get("lobby").ok_or("no lobby")?;
    Ok(lobby.engine.clone())
}

#[test]
fn an_engine_entry_takes_auto_or_a_name() {
    for entry in ["", ", engine: ~", ", engine: auto"] {
        assert_eq!(lobby_engine(entry), Ok(None), "{entry}");
    }
    let paper = EngineRef {
        name: "paper".into(),
        version: None,
    };
    assert_eq!(lobby_engine(", engine: paper"), Ok(Some(paper)));
}

#[test]
fn an_unknown_engine_stops_the_load() {
    for name in ["papr", "pumpkin@0.2.0"] {
        let text = SAMPLE.replace(
            "protocol: 777 }",
            &format!("protocol: 777, engine: \"{name}\" }}"),
        );
        let err = Runtime::build(Config::parse(&text).unwrap()).unwrap_err();
        assert_eq!(
            err,
            format!(
                "server lobby: unknown engine module \"{name}\" (available: generic, paper, pumpkin, vanilla)"
            )
        );
    }
}

#[test]
fn detection_has_one_switch() {
    assert!(Config::parse(SAMPLE).unwrap().detection.ping);
    let off = format!("{SAMPLE}detection:\n  ping: false\n");
    assert!(!Config::parse(&off).unwrap().detection.ping);
    let typo = format!("{SAMPLE}detection:\n  pings: false\n");
    let line = typo.lines().count();
    assert_eq!(
        Config::parse_checked(&typo).unwrap().1.unknown,
        [(
            Some(line),
            "unknown key detection.pings (did you mean ping?); it is ignored".to_string()
        )]
    );
}
