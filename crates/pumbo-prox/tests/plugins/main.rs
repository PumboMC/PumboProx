//! The plugin host in the proxy (E5): gates and closed logins seen by a real
//! client through the login of the proxy. Gates run after the login, with
//! the client in configuration (E6, so a gate can hold it in a virtual
//! world); a refusal is a configuration `disconnect`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../common/mod.rs"]
mod common;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use common::{module, start_proxy};
use pumbo_protocol::packets::login::{LoginCompression, LoginDisconnect, LoginStart};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::{PacketKind, Phase};
use pumbo_prox::plugins::Plugins;
use pumbo_testclient::client::Client;
use uuid::Uuid;

/// The test plugin of pumbo-host, built once for wasm32-wasip2.
fn test_plugin() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let target = root.join("target/wasm-plugins");
        let status = Command::new(env!("CARGO"))
            .current_dir(&root)
            .args([
                "build",
                "--locked",
                "-p",
                "pumbo-host-test-plugin",
                "--target",
                "wasm32-wasip2",
            ])
            .args(["--profile", "plugin", "--target-dir"])
            .arg(&target)
            .status()
            .expect("cargo build of the test plugin");
        assert!(status.success());
        target.join("wasm32-wasip2/plugin/pumbo_host_test_plugin.wasm")
    })
    .clone()
}

fn plugin_dir(tag: &str, with_wasm: bool) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pumbo-e5-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("auth.yml"),
        "id: auth\nversion: 0.1.0\napi: \"0.1\"\nevents: [gate, virtual-input]\ngate: { name: auth }\n",
    )
    .unwrap();
    if with_wasm {
        std::fs::copy(test_plugin(), dir.join("auth.wasm")).unwrap();
    }
    dir
}

fn config(dir: &std::path::Path) -> String {
    config_with(dir, "127.0.0.1:1")
}

fn config_with(dir: &std::path::Path, lobby: &str) -> String {
    format!(
        r#"
listener:
  - bind: "127.0.0.1:0"

login:
  online-mode: false

limits:
  connections-per-ip-per-second: 1000
  concurrent-per-ip: 1000

forwarding:
  mode: none

servers:
  lobby: {{ address: "{}" }}

routing:
  try: [lobby]

server-group:
  - name: all
    servers: [lobby]

plugins:
  dir: {:?}
  required-gates: [auth]
"#,
        lobby,
        dir.display().to_string()
    )
}

fn client_information(locale: &str) -> pumbo_protocol::packets::common::ClientInformation {
    pumbo_protocol::packets::common::ClientInformation {
        locale: locale.into(),
        view_distance: 2,
        chat_mode: 0,
        chat_colors: true,
        skin_parts: 0x7F,
        main_hand: 1,
        text_filtering: false,
        server_listing: true,
        particle_status: 0,
    }
}

/// Logs in and returns the first disconnect text (login or configuration).
async fn login(addr: SocketAddr, name: &str) -> Option<String> {
    login_with(addr, name, None).await
}

/// `settings_gap`: send `client_information` in its own write this long after the
/// acknowledgement (a client whose settings arrive in a later TCP segment).
async fn login_with(
    addr: SocketAddr,
    name: &str,
    settings_gap: Option<Duration>,
) -> Option<String> {
    let mut c = Client::connect(addr, module(777)).await.unwrap();
    c.send(&Intention {
        protocol: 777,
        address: "localhost".into(),
        port: 25565,
        intent: 2,
    })
    .await
    .unwrap();
    c.phase = Phase::Login;
    c.send(&LoginStart {
        name: name.into(),
        uuid: Uuid::nil(),
    })
    .await
    .unwrap();
    loop {
        let (k, f) = c.recv_within(Duration::from_secs(20)).await.unwrap();
        match k {
            Some(PacketKind::LoginCompression) => {
                let p: LoginCompression = c.decode(&f).unwrap();
                c.set_compression(p.threshold);
            }
            Some(PacketKind::LoginFinished) => break,
            Some(PacketKind::LoginDisconnect) => {
                let d: LoginDisconnect = c.decode(&f).unwrap();
                return Some(
                    pumbo_text::Component::from_json(&d.reason_json)
                        .unwrap()
                        .plain_text(),
                );
            }
            other => panic!("login: {other:?}"),
        }
    }
    // Settings in the same write as the acknowledgement, like the vanilla client.
    let mut out = c
        .frame(&pumbo_protocol::packets::login::LoginAcknowledged)
        .unwrap();
    c.phase = Phase::Configuration;
    if let Some(gap) = settings_gap {
        c.write_bytes(&out).await.unwrap();
        tokio::time::sleep(gap).await;
        out = Vec::new();
    }
    out.extend(c.frame(&client_information("pl_pl")).unwrap());
    c.write_bytes(&out).await.unwrap();
    loop {
        let Ok((k, f)) = c.recv_within(Duration::from_secs(20)).await else {
            return None;
        };
        if k == Some(PacketKind::Disconnect) {
            let d: pumbo_protocol::packets::common::Disconnect = c.decode(&f).unwrap();
            return Some(
                pumbo_text::Component::from_nbt(&d.reason)
                    .unwrap()
                    .plain_text(),
            );
        }
    }
}

mod commands;
mod gates;
