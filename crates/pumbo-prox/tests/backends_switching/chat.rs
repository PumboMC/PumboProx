//! Signed chat and `/msg` cancelled by the proxy on Pumpkin and Paper.

use super::*;

/// Printed with `Debug`.
#[allow(dead_code)]
#[derive(Debug)]
struct ChatRow {
    backend: String,
    sessions: bool,
    enforces: bool,
    signed_seen: u32,
    control: bool,
    delivered: usize,
    msg_after: bool,
    kicked: Option<String>,
    sender_messages: Vec<String>,
}

/// One scenario: two players, a session for the sender, a cancelled message
/// and `/msg`, then 10 messages and one `/msg`.
async fn chat_scenario(
    backend: &str,
    protocol: i32,
    sessions: bool,
    secret: &str,
    services: Option<&Services>,
) -> ChatRow {
    let secret_path = secret_file(&format!("e4-chat-{}", rand_tag()), secret);
    let cfg = format!(
        "listener:\n  - bind: \"127.0.0.1:{CHAT_PROXY_PORT}\"\nlogin:\n  online-mode: false\n\
         forwarding:\n  mode: modern\n  secret-file: \"{}\"\n\
         servers:\n  lobby: {{ address: \"127.0.0.1:{BACKEND_PORT}\", protocol: {protocol}, chat-session-forwarding: {sessions}, signed-chat-cancel: drop }}\n\
         routing:\n  try: [lobby]\n",
        toml_path(&secret_path)
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    proxy.set_chat_filter(Some(Arc::new(
        |_p: &pumbo_core::profile::GameProfile, input: ChatInput<'_>| match input {
            ChatInput::Message(m) => m.contains("secret"),
            ChatInput::Command(c) => c.contains("secret"),
        },
    )));
    let chat_id = pumbo_data::tables(ProtocolVersion(protocol))
        .unwrap()
        .packet_id(Phase::Play, Direction::Clientbound, "player_chat");
    let opts = |name: &str| {
        let mut o = JoinOptions::new(name);
        o.player_chat_id = chat_id;
        o
    };
    let mut sender = Player::join(addr, module(protocol), opts("PumboSend"))
        .await
        .unwrap();
    let mut observer = Player::join(addr, module(protocol), opts("PumboSee"))
        .await
        .unwrap();
    let enforces = sender.logins[0].enforces_secure_chat;
    let key = ChatKey::generate().unwrap();
    let expires = i64::try_from(
        (SystemTime::now() + Duration::from_secs(86_400))
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    let id = pumbo_identity::offline_uuid("PumboSend");
    let signature = match services {
        Some(s) => s.sign(&key.signed_payload(id, expires)),
        None => vec![0; 256],
    };
    sender
        .start_chat_session(key, expires, signature)
        .await
        .unwrap();
    settle(&mut sender, 1500).await;
    settle(&mut observer, 100).await;
    let seen = |o: &Player, text: &str| {
        o.c.log.iter().any(|f| {
            f.direction == Direction::Clientbound
                && f.phase == Phase::Play
                && f.payload.windows(text.len()).any(|w| w == text.as_bytes())
        })
    };
    // Control: a signed message before anything is cancelled.
    sender.chat("control message", None).await.unwrap();
    settle(&mut sender, 800).await;
    settle(&mut observer, 800).await;
    let control = seen(&observer, "control message");
    sender.chat("a secret", None).await.unwrap();
    settle(&mut sender, 300).await;
    sender
        .signed_command(
            "msg PumboSee secret two",
            &[("message", "secret two")],
            None,
        )
        .await
        .unwrap();
    settle(&mut sender, 300).await;
    for i in 0..10 {
        sender.chat(&format!("after {i}"), None).await.unwrap();
        settle(&mut sender, 400).await;
        settle(&mut observer, 50).await;
    }
    sender
        .signed_command("msg PumboSee after msg", &[("message", "after msg")], None)
        .await
        .unwrap();
    settle(&mut sender, 1000).await;
    settle(&mut observer, 1500).await;
    let delivered = (0..10)
        .filter(|i| seen(&observer, &format!("after {i}")))
        .count();
    let row = ChatRow {
        backend: backend.into(),
        sessions,
        enforces,
        signed_seen: observer.signed_chats,
        control,
        delivered,
        msg_after: seen(&observer, "after msg"),
        kicked: sender.disconnect.clone(),
        sender_messages: sender.messages.clone(),
    };
    sender.close().await;
    observer.close().await;
    proxy.stop();
    tokio::time::sleep(Duration::from_millis(500)).await;
    row
}

async fn settle(p: &mut Player, ms: u64) {
    let _ = p.pump(Duration::from_millis(ms), |_| false).await;
}

#[test]
#[ignore = "starts Pumpkin and Paper"]
fn chat_ack_backends() {
    let secret = "pumbo-e4-chat-secret-0123456789abcdef";
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut rows = Vec::new();
    let backend = SocketAddr::from(([127, 0, 0, 1], BACKEND_PORT));
    // Pumpkin.
    if let Some(bin) = std::env::var_os("PUMBO_PUMPKIN_BIN").map(PathBuf::from) {
        let template =
            std::fs::read_to_string(env_path("PUMBO_PUMPKIN_TEMPLATE", "pumpkin.toml.template"))
                .unwrap();
        let protocol = env_num("PUMBO_PUMPKIN_PROTOCOL", 777) as i32;
        let dir = work().join(format!("pumpkin-chat-{}", rand_tag()));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = pumpkin_config(&template, BACKEND_PORT, secret).replace(
            "[chat.anti_spam]\nenabled = true",
            "[chat.anti_spam]\nenabled = false",
        );
        std::fs::write(dir.join("pumpkin.toml"), cfg).unwrap();
        let pumpkin = Pumpkin::start(&bin, &dir);
        wait_port(backend);
        rows.push(rt.block_on(Box::pin(chat_scenario(
            "Pumpkin 0.2.0",
            protocol,
            true,
            secret,
            None,
        ))));
        let log = pumpkin.log();
        pumpkin.stop();
        for l in log
            .lines()
            .filter(|l| l.contains("chat") || l.contains("PumboSend"))
            .take(30)
        {
            eprintln!("pumpkin: {l}");
        }
    }
    // Paper with enforce-secure-profile false and true.
    if let Some(jar) = std::env::var_os("PUMBO_PAPER_JAR").map(PathBuf::from) {
        let jar = std::fs::canonicalize(jar).unwrap();
        let protocol = env_num("PUMBO_PAPER_PROTOCOL", 777) as i32;
        let services = Services::new(&work().join("services"));
        let _services_task = rt.block_on(services.serve());
        for enforce in [false, true] {
            let dir = work().join(format!("paper-{enforce}"));
            prepare_paper(&dir, &jar, secret, enforce);
            let paper = Paper::start(&dir, &jar);
            let t = Instant::now();
            while std::net::TcpStream::connect_timeout(&backend, Duration::from_millis(300))
                .is_err()
            {
                assert!(
                    t.elapsed() < Duration::from_secs(300),
                    "paper: {}",
                    Paper::log(&dir)
                );
                std::thread::sleep(Duration::from_millis(500));
            }
            for sessions in [true, false] {
                rows.push(rt.block_on(Box::pin(chat_scenario(
                    &format!("Paper 26.3 enforce-secure-profile={enforce}"),
                    protocol,
                    sessions,
                    secret,
                    Some(&services),
                ))));
            }
            paper.stop();
            for l in Paper::log(&dir)
                .lines()
                .filter(|l| l.contains("PumboSend") || l.contains("chat") || l.contains("Chat"))
                .take(40)
            {
                eprintln!("paper({enforce}): {l}");
            }
        }
    }
    for r in &rows {
        eprintln!("{r:?}");
    }
    assert!(
        !rows.is_empty(),
        "set PUMBO_PUMPKIN_BIN and/or PUMBO_PAPER_JAR"
    );
}
