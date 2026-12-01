//! One player connection: PROXY header, handshake, status or login, the
//! backend login with forwarding, then relaying configuration and play
//! (plan §2.2, §2.7, §2.9, §3.1).
//!
//! The order of the first join: the client finishes login
//! with the proxy and waits in configuration while the proxy logs in to the
//! backend; the play part (relaying, switching) is in `play`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use pumbo_core::listener::Incoming;
use pumbo_protocol::frame::{FrameConfig, FrameError};
use pumbo_protocol::packets::common::Disconnect;
use pumbo_protocol::packets::status::{Intention, PingRequest, PongResponse, StatusResponse};
use pumbo_protocol::packets::{self, Ctx, Packet};
use pumbo_protocol::types::{DecodeError, EncodeError};
use pumbo_protocol::{Direction, PacketKind, Phase, ProtocolVersion, RawFrame, VersionModule};
use pumbo_text::{Component, TextFormat};
use tokio::time::{Instant, timeout, timeout_at};
use tracing::{Instrument as _, debug, warn};

use crate::config::ProxyProtocol;
use crate::conn::{Conn, ConnError};
use crate::limits::IpReject;
use crate::metrics::{GaugeGuard, Metrics};
use crate::net::parse_proxy_header;
use crate::server::{ListenerSettings, Proxy, Runtime};
use crate::status;

mod backend;
mod login;

pub(crate) use backend::{BackendFail, BackendVersion, backend_login, backend_version};
pub use login::valid_name;
use login::{login, send_login_kick};
pub(crate) use login::{random_bytes, to_wire};

/// Frame limits from the client per phase (§2.7).
const MAX_HANDSHAKE_FRAME: usize = 1024;
const MAX_LOGIN_FRAME: usize = 8192;
/// Time to read a PROXY header on a trusted listener (§3.4).
const PROXY_HEADER_TIMEOUT: Duration = Duration::from_secs(2);

/// Why a phase ended early.
#[derive(Debug)]
pub(crate) enum Fail {
    /// Tell the client this, then close.
    Kick(Box<Component>),
    /// Broken or hostile peer: close without a message.
    Protocol(String),
    Closed,
    Timeout,
}

impl From<ConnError> for Fail {
    fn from(e: ConnError) -> Self {
        match e {
            ConnError::Closed | ConnError::Io(_) => Fail::Closed,
            ConnError::WriteTimeout => Fail::Timeout,
            ConnError::Frame(e) => Fail::Protocol(e.to_string()),
        }
    }
}

impl From<FrameError> for Fail {
    fn from(e: FrameError) -> Self {
        Fail::Protocol(e.to_string())
    }
}

impl From<DecodeError> for Fail {
    fn from(e: DecodeError) -> Self {
        Fail::Protocol(e.to_string())
    }
}

impl From<EncodeError> for Fail {
    fn from(e: EncodeError) -> Self {
        Fail::Protocol(format!("encoding: {e}"))
    }
}

fn kick(text: impl Into<String>) -> Fail {
    Fail::Kick(Box::new(Component::text(text)))
}

/// Entry point for an accepted connection.
pub async fn handle(proxy: Arc<Proxy>, listener: Arc<ListenerSettings>, incoming: Incoming) {
    let span = tracing::info_span!("session", id = %crate::logging::session_id());
    run(proxy, listener, incoming).instrument(span).await;
}

async fn run(proxy: Arc<Proxy>, listener: Arc<ListenerSettings>, incoming: Incoming) {
    let m = proxy.metrics.clone();
    Metrics::inc(&m.connections);
    let rt = proxy.runtime();
    let Ok(pending) = proxy.pending.clone().try_acquire_owned() else {
        Metrics::inc(&m.rejected_pending);
        return;
    };
    let pending_gauge = GaugeGuard::new(m.clone(), |m| &m.pending_logins);
    let limits = &rt.config.limits;
    let mut client = Conn::new(
        incoming.transport,
        FrameConfig {
            max_frame: MAX_HANDSHAKE_FRAME,
            ..FrameConfig::from_client()
        },
        FrameConfig::from_client(),
    );
    let mut peer = incoming.peer;
    if listener.proxy_protocol == ProxyProtocol::Required && !listener.is_trusted(peer.ip()) {
        Metrics::inc(&m.rejected_proxy_untrusted);
        let first = !listener
            .warned
            .swap(true, std::sync::atomic::Ordering::Relaxed);
        let why = format!(
            "listener {}: connection from {} refused: not in trusted-proxies, and proxy-protocol is required",
            listener.bind,
            proxy.ip(peer)
        );
        if first {
            warn!("{why} (more are logged at debug)");
        } else {
            debug!("{why}");
        }
        return;
    }
    if listener.proxy_protocol.on() && listener.is_trusted(peer.ip()) {
        match timeout(PROXY_HEADER_TIMEOUT, read_proxy_header(&mut client)).await {
            Ok(Ok(Some(source))) => peer = source,
            Ok(Ok(None)) => {}
            Ok(Err(e)) => {
                Metrics::inc(&m.rejected_proxy_header);
                debug!("PROXY header from {}: {e}", proxy.ip(peer));
                return;
            }
            Err(_) => {
                Metrics::inc(&m.rejected_proxy_header);
                return;
            }
        }
    }
    let _ip_guard = match proxy.ips.connect(peer.ip(), limits) {
        Ok(g) => g,
        Err(IpReject::Rate) => {
            debug!(
                "connection from {} refused: limits.connections-per-ip-per-second ({})",
                proxy.ip(peer),
                limits.connections_per_ip_per_second
            );
            return Metrics::inc(&m.rejected_ip_rate);
        }
        Err(IpReject::Concurrent) => {
            debug!(
                "connection from {} refused: limits.concurrent-per-ip ({})",
                proxy.ip(peer),
                limits.concurrent_per_ip
            );
            return Metrics::inc(&m.rejected_ip_concurrent);
        }
    };
    let hs_deadline = Instant::now() + Duration::from_millis(limits.handshake_timeout_ms);
    let first = match timeout_at(hs_deadline, handshake(&mut client)).await {
        Ok(Ok(h)) => h,
        Ok(Err(e)) => return note_fail(&m, &e),
        Err(_) => return Metrics::inc(&m.timeouts_handshake),
    };
    let intention = match first {
        First::Legacy(modern) => {
            Metrics::inc(&m.legacy_pings);
            let motd = rt.motd.plain_text();
            let reply = status::legacy_response(
                modern,
                &rt.version_name,
                &motd,
                proxy.online(),
                rt.config.status.max_players,
            );
            let _ = client.write_raw(&reply).await;
            client.shutdown().await;
            return;
        }
        First::Intention(i) => i,
    };
    let protocol = ProtocolVersion(intention.protocol);
    match intention.intent {
        Intention::STATUS => {
            if !proxy.ips.status(peer.ip(), limits) {
                return Metrics::inc(&m.rejected_status_rate);
            }
            Metrics::inc(&m.status_pings);
            // After the limit: this can read the tables of the version.
            let module =
                crate::versions::module(&proxy, &rt, protocol).unwrap_or_else(|| proxy.newest());
            let r = timeout_at(
                hs_deadline,
                answer_status(
                    &proxy,
                    &rt,
                    &mut client,
                    &*module,
                    protocol,
                    peer,
                    &intention,
                ),
            )
            .await;
            if let Ok(Err(e)) = r {
                note_fail(&m, &e);
            }
        }
        Intention::LOGIN | Intention::TRANSFER => {
            let module = crate::versions::module(&proxy, &rt, protocol);
            let login_module = module.clone().unwrap_or_else(|| proxy.newest());
            let deadline = Instant::now() + Duration::from_millis(limits.login_timeout_ms);
            let result = timeout_at(
                deadline,
                login(
                    &proxy,
                    &rt,
                    &mut client,
                    module.as_deref(),
                    &intention,
                    peer,
                ),
            )
            .await
            .unwrap_or(Err(Fail::Timeout));
            let (profile, guard, cmds) = match result {
                Ok(ok) => ok,
                Err(Fail::Kick(text)) => {
                    Metrics::inc(&m.logins_denied);
                    let format = TextFormat::for_protocol(intention.protocol);
                    let _ = send_login_kick(&mut client, &*login_module, format, &text).await;
                    client.shutdown().await;
                    return;
                }
                Err(Fail::Timeout) => return Metrics::inc(&m.timeouts_login),
                Err(e) => return note_fail(&m, &e),
            };
            drop(pending);
            drop(pending_gauge);
            let Some(module) = module else { return };
            let host = normalize_host(&intention.address);
            crate::play::run(
                &proxy, &rt, client, module, profile, guard, cmds, peer, &host,
            )
            .await;
        }
        _ => {
            Metrics::inc(&m.protocol_errors);
        }
    }
}

fn note_fail(m: &Metrics, e: &Fail) {
    match e {
        Fail::Protocol(why) => {
            Metrics::inc(&m.protocol_errors);
            debug!("protocol error: {why}");
        }
        Fail::Timeout => Metrics::inc(&m.timeouts_handshake),
        Fail::Kick(_) | Fail::Closed => {}
    }
}

async fn read_proxy_header(client: &mut Conn) -> Result<Option<SocketAddr>, String> {
    loop {
        match parse_proxy_header(client.buffered()) {
            Ok(Some((n, source))) => {
                client.consume(n);
                return Ok(source);
            }
            Ok(None) => {
                client.fill().await.map_err(|e| e.to_string())?;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

enum First {
    /// Pre-1.7 ping; `true` when the client sent `FE 01`.
    Legacy(bool),
    Intention(Intention),
}

async fn handshake(client: &mut Conn) -> Result<First, Fail> {
    while client.buffered().is_empty() {
        client.fill().await?;
    }
    if client.buffered().first() == Some(&0xFE) {
        if client.buffered().len() < 2 {
            let _ = timeout(Duration::from_millis(200), client.fill()).await;
        }
        return Ok(First::Legacy(client.buffered().get(1) == Some(&0x01)));
    }
    let (f, _) = client.read_frame().await?;
    if f.id != 0 {
        return Err(Fail::Protocol(format!("handshake with packet {}", f.id)));
    }
    let mut r = pumbo_protocol::types::Reader::new(&f.payload);
    // The handshake layout is the same in every version, so no module is needed.
    let intention = Intention {
        protocol: r.varint()?,
        address: r.string(255)?,
        port: r.u16()?,
        intent: r.varint()?,
    };
    r.finish()?;
    Ok(First::Intention(intention))
}

/// Host from the handshake: no Forge/FML suffix after `\0`, no trailing dot,
/// lower case (§3.2).
pub fn normalize_host(address: &str) -> String {
    address
        .split('\0')
        .next()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase()
}

pub(crate) fn ctx(module: &dyn VersionModule, direction: Direction) -> Ctx<'_> {
    Ctx::new(module, direction)
}

/// Queues a packet towards the client.
pub(crate) fn queue_out<P: Packet>(
    conn: &mut Conn,
    module: &dyn VersionModule,
    phase: Phase,
    p: &P,
) -> Result<(), Fail> {
    queue(conn, module, phase, Direction::Clientbound, p)
}

pub(crate) fn queue<P: Packet>(
    conn: &mut Conn,
    module: &dyn VersionModule,
    phase: Phase,
    direction: Direction,
    p: &P,
) -> Result<(), Fail> {
    let id = module.packet_id(phase, direction, P::KIND).ok_or_else(|| {
        Fail::Protocol(format!(
            "{:?} has no {:?} in {phase:?}",
            module.protocol(),
            P::KIND
        ))
    })?;
    let payload = packets::encode(p, &ctx(module, direction))?;
    conn.queue(id, &payload)?;
    Ok(())
}

fn expect<P: Packet>(
    module: &dyn VersionModule,
    phase: Phase,
    direction: Direction,
    f: &RawFrame,
) -> Result<P, Fail> {
    if module.packet_kind(phase, direction, f.id) != Some(P::KIND) {
        return Err(Fail::Protocol(format!(
            "expected {:?}, got packet {}",
            P::KIND,
            f.id
        )));
    }
    Ok(packets::decode(&f.payload, &ctx(module, direction))?)
}

async fn answer_status(
    proxy: &Proxy,
    rt: &Runtime,
    client: &mut Conn,
    module: &dyn VersionModule,
    protocol: ProtocolVersion,
    peer: SocketAddr,
    intention: &Intention,
) -> Result<(), Fail> {
    // Another version sees the newest listed one, so its client shows the
    // server as incompatible.
    let clients = &rt.config.versions.clients;
    let shown = if clients.admits(protocol) {
        protocol
    } else {
        clients.newest()
    };
    let mut answered = false;
    loop {
        let (f, _) = client.read_frame().await?;
        match module.packet_kind(Phase::Status, Direction::Serverbound, f.id) {
            // One status per connection, like vanilla: no amplification by repeats.
            Some(PacketKind::StatusRequest) if !answered => {
                answered = true;
                let mut motd = rt.motd.clone();
                let mut online = u32::try_from(proxy.online()).unwrap_or(u32::MAX);
                let mut max = rt.config.status.max_players;
                let mut favicon = rt.favicon.is_some();
                if let Some(p) = proxy.plugins.get() {
                    // Placeholders in the MOTD: push and cached values only,
                    // the status is a flood target (§5.8.3).
                    if rt.config.status.motd.contains('%') {
                        motd = p.render(None, &rt.config.status.motd);
                    }
                    let conn = crate::plugins::connection(
                        peer,
                        &normalize_host(&intention.address),
                        intention.protocol,
                    );
                    match p.status(conn, &motd, online, max, favicon).await {
                        pumbo_host::StatusOutcome::Keep => {}
                        pumbo_host::StatusOutcome::Change {
                            motd: m,
                            online: o,
                            max: x,
                            favicon: f,
                        } => (motd, online, max, favicon) = (m, o, x, f),
                        pumbo_host::StatusOutcome::Cancel => return Ok(()),
                    }
                }
                // A plugin can hide the icon, not add one.
                let icon = rt.favicon.as_deref().filter(|_| favicon);
                let json = status::status_json(
                    &rt.version_name,
                    shown.0,
                    online as usize,
                    max,
                    &motd,
                    icon,
                );
                queue_out(client, module, Phase::Status, &StatusResponse { json })?;
                client.flush().await?;
            }
            Some(PacketKind::PingRequest) => {
                let ping: PingRequest =
                    packets::decode(&f.payload, &ctx(module, Direction::Serverbound))?;
                queue_out(
                    client,
                    module,
                    Phase::Status,
                    &PongResponse { time: ping.time },
                )?;
                client.shutdown().await;
                return Ok(());
            }
            _ => return Err(Fail::Protocol(format!("status packet {}", f.id))),
        }
    }
}

pub(crate) async fn kick_in(
    client: &mut Conn,
    module: &dyn VersionModule,
    phase: Phase,
    text: &Component,
) -> Result<(), Fail> {
    let reason = text.to_nbt(TextFormat::for_protocol(module.protocol().0));
    queue_out(client, module, phase, &Disconnect { reason })?;
    client.flush().await?;
    Ok(())
}

/// Resolves once the proxy is stopping (also if it already is). The watch
/// guard is dropped inside, so callers stay `Send`.
pub async fn stopped(rx: &mut tokio::sync::watch::Receiver<bool>) {
    let _ = rx.wait_for(|stop| *stop).await;
}

/// Queues a frame to the other side: the received body when both sides use
/// the same compression threshold (no recompression, §2.2), otherwise
/// encoded again. A translated connection (E3b) has no body to pass on
/// (empty) and gets every frame through its translator.
pub(crate) fn forward(
    to: &mut Conn,
    f: &RawFrame,
    body: &Bytes,
    same_threshold: bool,
) -> Result<(), FrameError> {
    if same_threshold && !body.is_empty() && !to.translates() && !to.holds(f.id) {
        to.queue_body(body)
    } else {
        to.queue(f.id, &f.payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_hosts() {
        assert!(valid_name("Notch"));
        assert!(valid_name("jeb_"));
        assert!(valid_name("a"));
        assert!(!valid_name(""));
        assert!(!valid_name("seventeen_chars_x"));
        assert!(!valid_name("bad name"));
        assert!(!valid_name("zażółć"));
        assert_eq!(
            normalize_host("Play.Example.ORG.\0FML3\0"),
            "play.example.org"
        );
        assert_eq!(normalize_host("mc.example.org"), "mc.example.org");
    }
}
