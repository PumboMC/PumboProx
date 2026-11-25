//! Login with the client: authentication, encryption, compression, the profile on the wire.

use std::net::SocketAddr;
use std::sync::Arc;

use pumbo_core::identity::{AuthError, AuthOutcome, AuthRequest};
use pumbo_core::profile::{GameProfile, Property};
use pumbo_protocol::packets::common as pc;
use pumbo_protocol::packets::login::{
    EncryptionRequest, EncryptionResponse, LoginAcknowledged, LoginCompression, LoginDisconnect,
    LoginFinished, LoginStart,
};
use pumbo_protocol::packets::status::Intention;
use pumbo_protocol::{Direction, Phase, ProtocolVersion, VersionModule};
use pumbo_text::{Component, TextFormat};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{info, warn};
use uuid::Uuid;

use super::{Fail, MAX_LOGIN_FRAME, expect, kick, normalize_host, queue_out};
use crate::config::OnlineMode;
use crate::conn::Conn;
use crate::limits::Premium;
use crate::metrics::Metrics;
use crate::server::{PlayerGuard, Proxy, Runtime, SessionCmd};
use crate::status;

/// `format`: the client's own, also when the kick goes out in the frames of
/// another version.
pub(super) async fn send_login_kick(
    client: &mut Conn,
    module: &dyn VersionModule,
    format: TextFormat,
    text: &Component,
) -> Result<(), Fail> {
    let reason_json = text.to_json(format);
    queue_out(
        client,
        module,
        Phase::Login,
        &LoginDisconnect { reason_json },
    )?;
    client.flush().await?;
    Ok(())
}

/// Names the vanilla server accepts: 1–16 of `A-Z a-z 0-9 _` (§2.7).
pub fn valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], Fail> {
    let mut b = [0u8; N];
    aws_lc_rs::rand::fill(&mut b).map_err(|_| Fail::Protocol("no randomness".into()))?;
    Ok(b)
}

/// Login with the client: online or offline, encryption, compression,
/// `login_finished`, `login_acknowledged`. The client is in configuration
/// afterwards.
pub(super) async fn login(
    proxy: &Arc<Proxy>,
    rt: &Arc<Runtime>,
    client: &mut Conn,
    module: Option<&dyn VersionModule>,
    intention: &Intention,
    peer: SocketAddr,
) -> Result<(GameProfile, PlayerGuard, mpsc::Receiver<SessionCmd>), Fail> {
    let m = &proxy.metrics;
    let protocol = ProtocolVersion(intention.protocol);
    if intention.intent == Intention::TRANSFER && !rt.config.login.accept_transfers {
        return Err(Fail::Kick(Box::new(Component::translatable(
            "multiplayer.disconnect.transfers_disabled",
            Vec::new(),
        ))));
    }
    let module = crate::versions::check(proxy, rt, protocol, module).await?;
    client.inbound.max_frame = MAX_LOGIN_FRAME;
    let (f, _) = client.read_frame().await?;
    let start: LoginStart = expect(module, Phase::Login, Direction::Serverbound, &f)?;
    if !valid_name(&start.name) {
        return Err(kick("Invalid username."));
    }
    let login_cfg = &rt.config.login;
    let auth = &rt.modules.authenticator;
    // Plugins (E5): closed logins and `on-pre-login` may decide online mode.
    let plugins = proxy.plugins.get();
    let conn = crate::plugins::connection(
        peer,
        &normalize_host(&intention.address),
        intention.protocol,
    );
    let forced = match plugins {
        Some(p) => p
            .pre_login(conn.clone(), &start.name)
            .await
            .map_err(|t| Fail::Kick(Box::new(t)))?,
        None => None,
    };
    let online = match forced.map_or(login_cfg.online_mode(), |o| {
        if o {
            OnlineMode::Always
        } else {
            OnlineMode::Never
        }
    }) {
        OnlineMode::Always => true,
        OnlineMode::Never => false,
        OnlineMode::PerPlayer => {
            const TRY_LATER: &str =
                "Could not check your account right now. Please try again later.";
            let cache = &proxy.premium;
            match cache.check(&start.name, std::time::Instant::now()) {
                Premium::Known(premium) => {
                    Metrics::inc(&m.premium_cached);
                    premium
                }
                Premium::Throttled => {
                    Metrics::inc(&m.premium_throttled);
                    if cache.warn_due(std::time::Instant::now()) {
                        warn!("too many premium checks of new names; they are refused for now");
                    }
                    return Err(kick(TRY_LATER));
                }
                Premium::Ask => {
                    Metrics::inc(&m.premium_lookups);
                    let _slot = proxy.auth_slots.acquire().await.map_err(|_| Fail::Closed)?;
                    match auth.is_premium(&start.name).await {
                        Ok(premium) => {
                            cache.store(&start.name, premium, std::time::Instant::now());
                            premium
                        }
                        Err(AuthError::RateLimited) => {
                            Metrics::inc(&m.premium_rate_limited);
                            if cache.warn_due(std::time::Instant::now()) {
                                warn!(
                                    "the account service refuses premium checks (too many requests); new names are refused until it answers again"
                                );
                            }
                            return Err(kick(TRY_LATER));
                        }
                        Err(e) => {
                            Metrics::inc(&m.auth_unavailable);
                            warn!("premium check for {} failed: {e}", start.name);
                            return Err(kick(TRY_LATER));
                        }
                    }
                }
            }
        }
    };
    let mut authenticated = None;
    if online || login_cfg.encrypt_offline {
        let token = random_bytes::<4>()?;
        queue_out(
            client,
            module,
            Phase::Login,
            &EncryptionRequest {
                server_id: String::new(),
                public_key: proxy.key.public_der().to_vec(),
                verify_token: token.to_vec(),
                should_authenticate: online,
            },
        )?;
        client.flush().await?;
        let (f, _) = client.read_frame().await?;
        let resp: EncryptionResponse = expect(module, Phase::Login, Direction::Serverbound, &f)?;
        // Both values are decrypted before either is checked, and every
        // failure ends the same way, so the proxy is no padding oracle (§2.7).
        let secret = proxy.key.decrypt(&resp.shared_secret);
        let echoed = proxy.key.decrypt(&resp.verify_token);
        let secret = match (secret, echoed) {
            (Ok(s), Ok(t))
                if s.len() == 16
                    && aws_lc_rs::constant_time::verify_slices_are_equal(&t, &token).is_ok() =>
            {
                s
            }
            _ => return Err(Fail::Protocol("invalid encryption response".into())),
        };
        client
            .enable_encryption(&secret)
            .map_err(|e| Fail::Protocol(e.to_string()))?;
        if online {
            let server_hash = pumbo_identity::server_hash(&[b"", &secret, proxy.key.public_der()]);
            let _slot = proxy.auth_slots.acquire().await.map_err(|_| Fail::Closed)?;
            let started = Instant::now();
            let result = auth
                .authenticate(AuthRequest {
                    username: start.name.clone(),
                    server_hash,
                    client_ip: login_cfg.prevent_proxy_connections.then_some(peer.ip()),
                })
                .await;
            Metrics::inc(&m.auth_requests);
            Metrics::add(
                &m.auth_micros,
                u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX),
            );
            match result {
                Ok(AuthOutcome::Authenticated(p)) => authenticated = Some(p),
                Ok(AuthOutcome::Rejected) => {
                    Metrics::inc(&m.auth_failures);
                    return Err(Fail::Kick(Box::new(Component::translatable(
                        "multiplayer.disconnect.unverified_username",
                        Vec::new(),
                    ))));
                }
                Err(e) => {
                    Metrics::inc(&m.auth_unavailable);
                    warn!("authentication of {} failed: {e}", start.name);
                    return Err(kick(
                        "Authentication servers are unavailable. Please try again later.",
                    ));
                }
            }
        }
    }
    let mut profile = authenticated.unwrap_or_else(|| GameProfile {
        id: pumbo_identity::offline_uuid(&start.name),
        name: start.name.clone(),
        properties: Vec::new(),
    });
    if let Some(p) = plugins {
        // Profile patches, `on-login` and the gates (E5).
        profile = p
            .joined(profile, online, conn)
            .await
            .map_err(|t| Fail::Kick(Box::new(t)))?;
    }
    // After `joined`: a permission plugin knows the player only from there.
    let max = rt.config.limits.max_players;
    let join_full = || {
        crate::commands::permitted(
            proxy,
            rt,
            &crate::commands::Source::Player {
                id: profile.id,
                server: None,
            },
            "pumbo.proxy.join-full",
        )
    };
    let full = max > 0 && proxy.online() >= max as usize;
    let mut refused = full && !join_full();
    if refused && let Some(p) = plugins {
        // With `permissions.load-at: after-gates` the plugin has no set for
        // the player yet: load it now, only for a player a full network
        // would refuse.
        p.load_permissions_now(profile.id).await;
        refused = !join_full();
    }
    if refused {
        if let Some(p) = plugins {
            p.left(profile.id);
        }
        return Err(Fail::Kick(Box::new(status::parse_text(
            &rt.config.messages.network_full,
        ))));
    }
    let Some((guard, cmds)) = proxy.register_player(&profile, peer) else {
        return Err(kick("You are already connected to this proxy."));
    };
    Metrics::inc(if online {
        &m.logins_online
    } else {
        &m.logins_offline
    });
    let threshold = login_cfg.compression_threshold;
    if threshold >= 0 {
        queue_out(
            client,
            module,
            Phase::Login,
            &LoginCompression { threshold },
        )?;
        client.flush().await?;
        client.set_compression(threshold);
    }
    let session_id = Uuid::from_bytes(random_bytes::<16>()?);
    queue_out(
        client,
        module,
        Phase::Login,
        &LoginFinished {
            profile: to_wire(&profile),
            strict_error_handling: true,
            session_id: Some(session_id),
        },
    )?;
    client.flush().await?;
    let (f, _) = client.read_frame().await?;
    let _: LoginAcknowledged = expect(module, Phase::Login, Direction::Serverbound, &f)?;
    client.inbound.max_frame = pumbo_protocol::frame::MAX_FRAME;
    info!(
        "{} ({}) logged in from {}, {}",
        profile.name,
        profile.id,
        proxy.ip(peer),
        if online { "online" } else { "offline" }
    );
    Ok((profile, guard, cmds))
}

pub(crate) fn to_wire(p: &GameProfile) -> pc::GameProfile {
    pc::GameProfile {
        id: p.id,
        name: p.name.clone(),
        properties: p
            .properties
            .iter()
            .map(|p| pc::Property {
                name: p.name.clone(),
                value: p.value.clone(),
                signature: p.signature.clone(),
            })
            .collect(),
    }
}

pub(super) fn from_wire(p: &pc::GameProfile) -> GameProfile {
    GameProfile {
        id: p.id,
        name: p.name.clone(),
        properties: p
            .properties
            .iter()
            .map(|p| Property {
                name: p.name.clone(),
                value: p.value.clone(),
                signature: p.signature.clone(),
            })
            .collect(),
    }
}
