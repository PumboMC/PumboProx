//! What belongs to one server and does not follow the player to the next one.

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn messaging_channel_and_client_brand() {
    let lobby = Backend::start(spec("lobby")).await;
    let games = Backend::start(spec("games")).await;
    let cfg = config(
        &[("lobby", &lobby), ("games", &games)],
        "messaging-channel:\n  subchannels: [Connect, UUID, GetServer, GetServers, PlayerCount, PlayerList, ConnectOther]\n",
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    let mut p = join(addr, "Courier").await;
    // From a client the channel is dropped.
    p.c.send(&ServerboundCustomPayload {
        channel: messaging::CHANNEL.into(),
        data: messaging::request(&["Connect", "games"]),
    })
    .await
    .unwrap();
    let ask = |parts: &[&str]| Ctl::Payload(messaging::CHANNEL, messaging::request(parts));
    for parts in [
        vec!["GetServers"],
        vec!["GetServer"],
        vec!["UUID"],
        vec!["IP"],
        vec!["PlayerCount", "ALL"],
        vec!["PlayerList", "lobby"],
    ] {
        lobby.ctl(ask(&parts));
    }
    assert!(until(&mut p, &lobby, |l| l.payloads.len() >= 5).await);
    let replies = lobby.with(|l| l.payloads.clone());
    let parse = |i: usize, n: usize| messaging::parse_reply(&replies[i].1, n).unwrap();
    assert!(replies.iter().all(|(c, _)| c == messaging::CHANNEL));
    assert_eq!(parse(0, 2).0, ["GetServers", "games, lobby"]);
    // The client's own request never reached the backend.
    assert!(
        replies
            .iter()
            .all(|(_, d)| messaging::parse_reply(d, 1).unwrap().0[0] != "Connect")
    );
    assert_eq!(parse(1, 2).0, ["GetServer", "lobby"]);
    assert_eq!(
        parse(2, 2).0,
        [
            "UUID".to_string(),
            pumbo_identity::offline_uuid("Courier").simple().to_string()
        ]
    );
    // IP is off in this config: no answer, so the next reply is PlayerCount.
    assert_eq!(
        parse(3, 2),
        (vec!["PlayerCount".into(), "ALL".into()], Some(1))
    );
    assert_eq!(parse(4, 3).0, ["PlayerList", "lobby", "Courier"]);
    // Connect moves the sender, ConnectOther another player.
    lobby.ctl(ask(&["Connect", "games"]));
    next_login(&mut p).await;
    let mut other = join(addr, "Other").await;
    games.ctl(ask(&["ConnectOther", "Other", "games"]));
    next_login(&mut other).await;
    // The client's brand reached both servers.
    games.with(|l| assert_eq!(l.brands, ["vanilla", "vanilla"]));
    assert_eq!(
        proxy.find_player("other").unwrap().server.as_deref(),
        Some("games")
    );
    p.close().await;
    other.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn resource_packs_are_kept_or_popped_across_switches() {
    let pack = Uuid::from_u128(0x9ac4);
    let a = Backend::start(Spec {
        pack: Some((pack, "aaaa")),
        ..spec("a")
    })
    .await;
    let b = Backend::start(Spec {
        pack: Some((pack, "aaaa")),
        ..spec("b")
    })
    .await;
    let other = Uuid::from_u128(0x0123);
    let c = Backend::start(Spec {
        pack: Some((other, "cccc")),
        ..spec("c")
    })
    .await;
    let (proxy, addr) = start_proxy(&config(&[("a", &a), ("b", &b), ("c", &c)], "")).await;
    let mut p = join(addr, "Packer").await;
    assert_eq!(p.packs_pushed, [pack]);
    p.command("server b").await.unwrap();
    next_login(&mut p).await;
    // Same pack: not sent again; the proxy answered b itself.
    assert_eq!(p.packs_pushed, [pack]);
    b.with(|l| assert_eq!(l.pack_statuses, [(pack, 3), (pack, 4), (pack, 0)]));
    p.command("server c").await.unwrap();
    next_login(&mut p).await;
    // Another pack: pushed, and the old one popped when c's configuration ends.
    assert_eq!(p.packs_pushed, [pack, other]);
    assert_eq!(p.packs_popped, [Some(pack)]);
    // Statuses go only to the server that sent the pack.
    c.with(|l| assert!(l.pack_statuses.iter().all(|(id, _)| *id == other)));
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn cleanup_before_switch_and_bundles() {
    let lobby = Backend::start(Spec {
        play_extras: true,
        ..spec("lobby")
    })
    .await;
    let games = Backend::start(spec("games")).await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("games", &games)], "")).await;
    let mut p = join(addr, "Tidy").await;
    assert!(
        p.pump(WAIT, |p| saw(p, Phase::Play, PacketKind::ShowDialog) == 1)
            .await
            .unwrap()
    );
    // The server opens a bundle; the switch waits for its end.
    lobby.ctl(Ctl::Bundle);
    assert!(
        p.pump(WAIT, |p| saw(p, Phase::Play, PacketKind::BundleDelimiter)
            == 1)
            .await
            .unwrap()
    );
    p.command("server games").await.unwrap();
    p.pump(Duration::from_millis(800), |_| false).await.unwrap();
    assert_eq!(p.reconfigurations, 0, "start_configuration inside a bundle");
    lobby.ctl(Ctl::Bundle);
    next_login(&mut p).await;
    let play: Vec<PacketKind> = p
        .kinds
        .iter()
        .filter(|(ph, k)| *ph == Phase::Play && *k != PacketKind::KeepAlive)
        .map(|(_, k)| *k)
        .collect();
    let start = play
        .iter()
        .position(|k| *k == PacketKind::StartConfiguration)
        .unwrap();
    assert_eq!(
        &play[start - 5..=start],
        [
            PacketKind::BundleDelimiter,
            PacketKind::BossEvent,
            PacketKind::TabList,
            PacketKind::ClearTitles,
            PacketKind::ClearDialog,
            PacketKind::StartConfiguration
        ]
    );
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn links_and_report_details_set_in_play_go_with_their_server() {
    let lobby = Backend::start(spec("lobby")).await;
    let games = Backend::start(spec("games")).await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("games", &games)], "")).await;
    let mut p = join(addr, "Linked").await;
    lobby.ctl(Ctl::Links);
    assert!(
        p.pump(WAIT, |p| saw(
            p,
            Phase::Play,
            PacketKind::CustomReportDetails
        ) == 1)
            .await
            .unwrap()
    );
    p.command("server games").await.unwrap();
    next_login(&mut p).await;
    // Empty ones in the configuration of the next server.
    assert_eq!(saw(&p, Phase::Configuration, PacketKind::ServerLinks), 1);
    assert_eq!(
        saw(&p, Phase::Configuration, PacketKind::CustomReportDetails),
        1
    );
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn each_server_has_its_own_cookies() {
    let lobby = Backend::start(Spec {
        login_cookie: Some("pumbo:seen"),
        ..spec("lobby")
    })
    .await;
    let games = Backend::start(spec("games")).await;
    let (proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("games", &games)], "")).await;
    let mut p = join(addr, "Baker").await;
    let none = ("pumbo:seen".to_string(), None);
    assert_eq!(
        lobby.with(|l| l.cookies.clone()),
        std::slice::from_ref(&none)
    );
    lobby.ctl(Ctl::StoreCookie("pumbo:seen", vec![1, 2, 3]));
    lobby.ctl(Ctl::CookieRequest("pumbo:seen"));
    let stored = ("pumbo:seen".to_string(), Some(vec![1, 2, 3]));
    assert!(until(&mut p, &lobby, |l| l.cookies.len() == 2).await);
    assert_eq!(lobby.with(|l| l.cookies[1].clone()), stored);
    // Another server neither reads nor replaces it.
    p.command("server games").await.unwrap();
    next_login(&mut p).await;
    games.ctl(Ctl::CookieRequest("pumbo:seen"));
    games.ctl(Ctl::StoreCookie("pumbo:seen", vec![9]));
    assert!(until(&mut p, &games, |l| l.cookies.len() == 1).await);
    assert_eq!(games.with(|l| l.cookies.clone()), [none]);
    // Back on the first server: its login gets its cookie.
    p.command("server lobby").await.unwrap();
    next_login(&mut p).await;
    assert_eq!(lobby.with(|l| l.cookies[2].clone()), stored);
    // A server that stores too much: dropped, the player stays.
    lobby.ctl(Ctl::StoreCookie("pumbo:big", vec![0; 6000]));
    lobby.ctl(Ctl::CookieRequest("pumbo:big"));
    assert!(until(&mut p, &lobby, |l| l.cookies.len() == 4).await);
    assert_eq!(lobby.with(|l| l.cookies[3].1.clone()), None);
    assert!(p.disconnect.is_none());
    for kind in [PacketKind::StoreCookie, PacketKind::CookieRequest] {
        assert_eq!(saw(&p, Phase::Play, kind), 0, "{kind:?}");
    }
    p.close().await;
    proxy.stop();

    // allow-transfers: the client's own cookies, which go with a transfer.
    let cfg = config(&[("games", &games)], "").replace(
        &format!("protocol: {PROTOCOL} }}"),
        &format!("protocol: {PROTOCOL}, allow-transfers: true }}"),
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    let mut p = join(addr, "Traveller").await;
    games.ctl(Ctl::StoreCookie("pumbo:seen", vec![4]));
    games.ctl(Ctl::CookieRequest("pumbo:seen"));
    assert!(until(&mut p, &games, |l| l.cookies.len() == 2).await);
    assert_eq!(saw(&p, Phase::Play, PacketKind::StoreCookie), 1);
    p.close().await;
    proxy.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn too_much_configuration_falls_back() {
    let lobby = Backend::start(spec("lobby")).await;
    let big = Backend::start(Spec {
        config_bulk: 30_000,
        ..spec("big")
    })
    .await;
    let cfg = config(
        &[("lobby", &lobby), ("big", &big)],
        "  config-buffer-bytes: 10000\n",
    );
    let (proxy, addr) = start_proxy(&cfg).await;
    let mut p = join(addr, "Greedy").await;
    p.ack_delay = Duration::from_millis(500);
    p.command("server big").await.unwrap();
    next_login(&mut p).await;
    // The client had left lobby already, so it goes back there with a notice.
    assert_eq!(
        proxy.find_player("greedy").unwrap().server.as_deref(),
        Some("lobby")
    );
    assert!(
        message(&mut p, "You were moved to lobby").await,
        "{:?}",
        p.messages
    );
    p.close().await;
    proxy.stop();
}

/// The client gets nothing of the play state while it has no level: none of
/// the old server's packets after `start_configuration`, and none of the new
/// server's before its play `login`. Pumpkin 0.2.0 can send a sound before the login, as it
/// adds a joining player to the world first; vanilla 26.3 then disconnects
/// with "Network Protocol Error" (`ClientboundSoundPacket`, no level).
#[tokio::test(flavor = "multi_thread")]
async fn no_play_packets_reach_a_client_without_a_level() {
    let lobby = Backend::start(Spec {
        noisy: true,
        ..spec("lobby")
    })
    .await;
    let next = Backend::start(Spec {
        sound_before_login: true,
        ..spec("next")
    })
    .await;
    let (_proxy, addr) = start_proxy(&config(&[("lobby", &lobby), ("next", &next)], "")).await;
    let mut p = join(addr, "Listener").await;
    let _ = p.pump(Duration::from_millis(300), |_| false).await;
    p.command("server next").await.unwrap();
    next_login(&mut p).await;
    let m = module(PROTOCOL);
    let cb = Ctx::new(&*m, Direction::Clientbound);
    let (noise, early) = (
        packets::encode(&sound(NOISE), &cb).unwrap(),
        packets::encode(&sound(EARLY_SOUND), &cb).unwrap(),
    );
    let got: Vec<_> =
        p.c.log
            .iter()
            .filter(|r| r.direction == Direction::Clientbound)
            .map(|r| (m.packet_kind(r.phase, r.direction, r.id), &r.payload[..]))
            .collect();
    let start = got
        .iter()
        .position(|(k, _)| *k == Some(PacketKind::StartConfiguration))
        .expect("the switch");
    let noise_at: Vec<usize> = (0..got.len()).filter(|i| got[*i].1 == noise).collect();
    assert!(
        noise_at.first().is_some_and(|i| *i < start),
        "no noise before the switch"
    );
    assert!(
        noise_at.iter().all(|i| *i < start),
        "the old server's sound after start_configuration: {:?}",
        &got[start..]
    );
    assert!(
        got.iter().all(|(_, payload)| *payload != early),
        "the new server's sound before its login reached the client"
    );
    // After its configuration the client's first play packet is the login;
    // only the proxy's ping, which needs no level, comes before it.
    let finish = got
        .iter()
        .rposition(|(k, _)| *k == Some(PacketKind::FinishConfiguration))
        .unwrap();
    let first = got[finish + 1..]
        .iter()
        .find(|(k, _)| *k != Some(PacketKind::Ping));
    assert_eq!(
        first.map(|(k, _)| *k),
        Some(Some(PacketKind::Login)),
        "{:?}",
        &got[finish..]
    );
}
