//! Login to a backend: its version, the handshake with forwarding and the login phase.

use std::collections::HashMap;
use std::sync::Arc;

use pumbo_core::profile::ForwardedPlayer;
use pumbo_core::routing::BackendInfo;
use pumbo_core::translate::{PacketTranslator, TranslationPlan};
use pumbo_protocol::frame::FrameConfig;
use pumbo_protocol::packets;
use pumbo_protocol::packets::common::{CookieRequest, CookieResponse};
use pumbo_protocol::packets::login::{
    CustomQuery, CustomQueryAnswer, LoginAcknowledged, LoginCompression, LoginDisconnect,
    LoginFinished, LoginStart,
};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::types::DecodeError;
use pumbo_protocol::{Direction, PacketKind, Phase, ProtocolVersion, VersionModule};
use tokio::net::TcpStream;
use tracing::debug;

use super::login::from_wire;
use super::{Fail, ctx, queue};
use crate::config::split_host_port;
use crate::conn::{Conn, ConnError};
use crate::server::{Proxy, Runtime};

/// Why connecting to one backend failed.
#[derive(Debug)]
pub(crate) enum BackendFail {
    /// The backend refused the player (`login_disconnect`, JSON text).
    Refused(String),
    /// Not reachable or broken; the next candidate may work.
    Unavailable(String),
    /// A plugin sent the player to another server (`on-server-connect`, E5).
    Redirect(String),
}

impl From<ConnError> for BackendFail {
    fn from(e: ConnError) -> Self {
        BackendFail::Unavailable(e.to_string())
    }
}

impl From<DecodeError> for BackendFail {
    fn from(e: DecodeError) -> Self {
        BackendFail::Unavailable(format!("decoding: {e}"))
    }
}

impl From<Fail> for BackendFail {
    fn from(e: Fail) -> Self {
        BackendFail::Unavailable(format!("{e:?}"))
    }
}

/// A backend's version module and the translator between it and the client.
pub(crate) type BackendVersion = (Arc<dyn VersionModule>, Option<Box<dyn PacketTranslator>>);

/// The backend's version and the translator between it and the client, if the
/// translation chain lets this client on this backend (plan §1.1, E3b).
pub(crate) fn backend_version(
    proxy: &Proxy,
    rt: &Runtime,
    client: ProtocolVersion,
    backend: Option<ProtocolVersion>,
) -> Option<BackendVersion> {
    match crate::versions::plan(rt, client, backend)? {
        TranslationPlan::Passthrough => Some((proxy.versions.get(client)?.clone(), None)),
        TranslationPlan::Translate(t) => Some((proxy.versions.get(backend?)?.clone(), Some(t))),
    }
}

pub(crate) async fn backend_login(
    rt: &Runtime,
    module: &dyn VersionModule,
    backend: &BackendInfo,
    player: &ForwardedPlayer,
    cookies: &HashMap<String, Vec<u8>>,
) -> Result<Conn, BackendFail> {
    let address = backend.address.as_str();
    let (host, port) = split_host_port(address)
        .ok_or_else(|| BackendFail::Unavailable(format!("bad address {address}")))?;
    let forwarding = rt.modules.forwarding.of(&backend.name);
    // A server without forwarding: only the addresses the loopback rule
    // checked, never the address as written.
    let stream = if forwarding.requires_local_backend() {
        let addrs = rt.local_addresses_of(&backend.name).ok_or_else(|| {
            BackendFail::Unavailable("no checked address for a server without forwarding".into())
        })?;
        TcpStream::connect(addrs).await
    } else {
        TcpStream::connect(address).await
    }
    .map_err(|e| BackendFail::Unavailable(format!("connect: {e}")))?;
    let _ = stream.set_nodelay(true);
    let mut conn = Conn::new(
        Box::pin(stream),
        // Backends are trusted to frame correctly; lenient like the vanilla client.
        FrameConfig {
            strict: false,
            ..FrameConfig::from_backend()
        },
        FrameConfig::from_client(),
    );
    let sb = Direction::Serverbound;
    queue(
        &mut conn,
        module,
        Phase::Handshake,
        sb,
        &Intention {
            protocol: module.protocol().0,
            address: forwarding.handshake_address(host, player),
            port,
            intent: Intention::LOGIN,
        },
    )?;
    queue(
        &mut conn,
        module,
        Phase::Login,
        sb,
        &LoginStart {
            name: player.profile.name.clone(),
            uuid: player.profile.id,
        },
    )?;
    conn.flush().await?;
    let cb = ctx(module, Direction::Clientbound);
    let mut forwarded = false;
    loop {
        let (f, _) = conn.read_frame().await?;
        match module.packet_kind(Phase::Login, Direction::Clientbound, f.id) {
            Some(PacketKind::CustomQuery) => {
                let q: CustomQuery = packets::decode(&f.payload, &cb)?;
                let data = match forwarding.answer_login_query(&q.channel, &q.data, player) {
                    Some(Ok(d)) => {
                        forwarded = true;
                        Some(d)
                    }
                    Some(Err(e)) => {
                        return Err(BackendFail::Unavailable(format!("forwarding: {e}")));
                    }
                    None => None,
                };
                queue(
                    &mut conn,
                    module,
                    Phase::Login,
                    sb,
                    &CustomQueryAnswer {
                        message_id: q.message_id,
                        data,
                    },
                )?;
                conn.flush().await?;
            }
            Some(PacketKind::LoginCompression) => {
                let c: LoginCompression = packets::decode(&f.payload, &cb)?;
                conn.set_compression(c.threshold);
            }
            Some(PacketKind::CookieRequest) => {
                let c: CookieRequest = packets::decode(&f.payload, &cb)?;
                queue(
                    &mut conn,
                    module,
                    Phase::Login,
                    sb,
                    &CookieResponse {
                        payload: cookies.get(&c.key).cloned(),
                        key: c.key,
                    },
                )?;
                conn.flush().await?;
            }
            Some(PacketKind::Hello) => {
                return Err(BackendFail::Unavailable(
                    "backend is in online mode; set online_mode = false on it".into(),
                ));
            }
            Some(PacketKind::LoginDisconnect) => {
                let d: LoginDisconnect = packets::decode(&f.payload, &cb)?;
                return Err(BackendFail::Refused(d.reason_json));
            }
            Some(PacketKind::LoginFinished) => {
                let done: LoginFinished = packets::decode(&f.payload, &cb)?;
                let seen = from_wire(&done.profile);
                if forwarding.expects_login_query() {
                    if !forwarded {
                        return Err(BackendFail::Unavailable(
                            "backend did not ask for the player's identity; enable modern forwarding on it (Pumpkin: [networking.proxy.velocity], Paper: proxies.velocity)".into(),
                        ));
                    }
                    if seen.id != player.profile.id || seen.name != player.profile.name {
                        return Err(BackendFail::Unavailable(format!(
                            "backend changed the identity to {} ({})",
                            seen.name, seen.id
                        )));
                    }
                } else if seen.id != player.profile.id {
                    debug!("backend uses UUID {} (no forwarding)", seen.id);
                }
                queue(&mut conn, module, Phase::Login, sb, &LoginAcknowledged)?;
                conn.flush().await?;
                return Ok(conn);
            }
            _ => {
                return Err(BackendFail::Unavailable(format!(
                    "unexpected login packet {}",
                    f.id
                )));
            }
        }
    }
}
