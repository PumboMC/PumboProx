//! What waits for a client between its acknowledgement of a new phase and its
//! first packet in that phase.

use pumbo_protocol::packets::common::{KeepAlive, Ping, Pong};
use pumbo_protocol::packets::configuration::FinishConfiguration;
use pumbo_protocol::packets::world::ChunkBatchFinished;
use pumbo_protocol::packets::{self, Ctx};
use pumbo_protocol::{Direction, PacketKind, Phase, RawFrame, VersionModule};

use super::test_rig::{
    Rig, attach, from_backend, from_client, login, of_kind, switch, to_backend, to_client,
};

fn ping(m: &dyn VersionModule, phase: Phase, frames: &[RawFrame]) -> Pong {
    let cb = Direction::Clientbound;
    let pings = of_kind(m, phase, cb, PacketKind::Ping, frames);
    assert_eq!(pings.len(), 1, "one ping with the acknowledgement");
    let p: Ping = packets::decode(&pings[0].payload, &Ctx::new(m, cb)).unwrap();
    Pong { id: p.id }
}

/// The vanilla client answers `chunk_batch_finished` and `keep_alive` on its
/// network thread: before its first packet after the acknowledgement they
/// would reach it while it cannot send yet. Everything else goes on, and the
/// pong that ends the wait is the proxy's own.
#[tokio::test]
async fn answered_packets_wait_for_the_client_after_its_acknowledgement() {
    let (rig, cmds) = Rig::new("");
    let m = &*rig.module;
    let (cfg, pl, cb, sb) = (
        Phase::Configuration,
        Phase::Play,
        Direction::Clientbound,
        Direction::Serverbound,
    );
    let (mut play, mut client) = rig.session(cmds);
    let mut lobby = attach(&mut play, "lobby");
    from_backend(&mut play, &mut lobby, cfg, &FinishConfiguration).await;
    let _ = to_client(&mut play, &mut client).await;
    from_client(&mut play, &mut client, cfg, &FinishConfiguration).await;
    let _ = to_backend(&mut play, &mut lobby).await;
    from_backend(&mut play, &mut lobby, pl, &login()).await;
    from_backend(&mut play, &mut lobby, pl, &ChunkBatchFinished { size: 1 }).await;
    from_backend(&mut play, &mut lobby, pl, &KeepAlive { id: 9 }).await;
    let got = to_client(&mut play, &mut client).await;
    assert_eq!(of_kind(m, pl, cb, PacketKind::Login, &got).len(), 1);
    let waiting = [PacketKind::ChunkBatchFinished, PacketKind::KeepAlive];
    for k in waiting {
        assert!(of_kind(m, pl, cb, k, &got).is_empty(), "{k:?} went out");
    }
    let pong = ping(m, pl, &got);
    from_client(&mut play, &mut client, pl, &pong).await;
    let got = to_client(&mut play, &mut client).await;
    let kinds: Vec<_> = got.iter().map(|f| m.packet_kind(pl, cb, f.id)).collect();
    assert_eq!(kinds, waiting.map(Some));
    assert!(to_backend(&mut play, &mut lobby).await.is_empty());

    // The same after `configuration_acknowledged`, for `keep_alive`.
    let mut games = switch(&mut play, &mut client, "games").await;
    from_backend(&mut play, &mut games, cfg, &KeepAlive { id: 10 }).await;
    let got = to_client(&mut play, &mut client).await;
    assert!(of_kind(m, cfg, cb, PacketKind::KeepAlive, &got).is_empty());
    let pong = ping(m, cfg, &got);
    from_client(&mut play, &mut client, cfg, &pong).await;
    let got = to_client(&mut play, &mut client).await;
    assert_eq!(of_kind(m, cfg, cb, PacketKind::KeepAlive, &got).len(), 1);
    let to_games = to_backend(&mut play, &mut games).await;
    assert!(of_kind(m, cfg, sb, PacketKind::Pong, &to_games).is_empty());
}
