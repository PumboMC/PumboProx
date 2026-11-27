//! The functions of the WASM bindings, backed by the mock host.

use super::*;

pub mod players {
    use super::*;
    pub use crate::bindings::pumbo::prox::players::ConnectError;

    pub fn all() -> Vec<PlayerInfo> {
        with(|h| h.players.values().cloned().collect())
    }

    pub fn get(id: PlayerId) -> Option<PlayerInfo> {
        with(|h| h.players.get(&id).cloned())
    }

    pub fn find(name: &str) -> Option<PlayerInfo> {
        with(|h| {
            h.players
                .values()
                .find(|p| p.profile.name.eq_ignore_ascii_case(name))
                .cloned()
        })
    }

    pub fn send_message(id: PlayerId, msg: &Text) {
        record(id, Sent::Message(msg.clone()));
    }

    pub fn send_action_bar(id: PlayerId, msg: &Text) {
        record(id, Sent::ActionBar(msg.clone()));
    }

    pub fn send_title(id: PlayerId, title: &Text, subtitle: &Text, _: TitleTimes) {
        record(id, Sent::Title(title.clone(), subtitle.clone()));
    }

    pub fn clear_title(id: PlayerId) {
        record(id, Sent::ClearTitle);
    }

    pub fn play_sound(id: PlayerId, sound: &str, _: f32, _: f32) {
        record(id, Sent::Sound(sound.into()));
    }

    pub fn tab_header_footer(id: PlayerId, header: &Text, footer: &Text) {
        record(id, Sent::TabHeaderFooter(header.clone(), footer.clone()));
    }

    pub fn kick(id: PlayerId, reason: &Text) {
        record(id, Sent::Kick(reason.clone()));
    }

    pub async fn connect(id: PlayerId, server: String) -> Result<(), ConnectError> {
        let known = with(|h| h.servers.is_empty() || h.servers.iter().any(|s| s.name == server));
        if !known {
            return Err(ConnectError::UnknownServer);
        }
        with(|h| match h.players.get_mut(&id) {
            Some(p) => {
                p.server = Some(server.clone());
                p.context.server = Some(server);
                Ok(())
            }
            None => Err(ConnectError::Cancelled),
        })
    }

    pub async fn reconnect(id: PlayerId) -> Result<(), ConnectError> {
        with(|h| {
            if h.players.contains_key(&id) {
                Ok(())
            } else {
                Err(ConnectError::Cancelled)
            }
        })
    }

    pub fn set_property(id: PlayerId, prop: &Property) -> Result<(), String> {
        record(id, Sent::SetProperty(prop.clone()));
        Ok(())
    }

    pub fn remove_property(id: PlayerId, name: &str) -> Result<(), String> {
        record(id, Sent::RemoveProperty(name.into()));
        Ok(())
    }
}

pub mod bossbar {
    use super::*;
    use crate::bindings::pumbo::prox::types::{BossbarColor, BossbarOverlay};

    pub struct Bar {
        pub id: u64,
    }

    impl Bar {
        pub fn new(_: &Text, _: f32, _: BossbarColor, _: BossbarOverlay) -> Bar {
            Bar { id: next_id() }
        }

        pub fn set_title(&self, _: &Text) {}

        pub fn set_progress(&self, _: f32) {}

        pub fn show(&self, id: PlayerId) {
            record(id, Sent::BarShown(self.id));
        }

        pub fn hide(&self, id: PlayerId) {
            record(id, Sent::BarHidden(self.id));
        }
    }
}

pub mod servers {
    use super::*;

    pub fn all() -> Vec<ServerInfo> {
        with(|h| h.servers.clone())
    }
}

pub mod commands {
    use super::*;

    pub fn register(spec: &CommandSpec) -> Result<(), String> {
        with(|h| {
            if h.commands.iter().any(|c| c.name == spec.name) {
                return Err(format!("command \"{}\" is registered", spec.name));
            }
            h.commands.push(spec.clone());
            Ok(())
        })
    }
}

pub mod gates {
    use super::*;

    pub fn release(id: PlayerId) -> Result<(), String> {
        with(|h| h.released.push(id));
        Ok(())
    }
}

/// The virtual world: calls are recorded per player, `enter` and
/// `release` set `in_virtual` of the player.
pub mod virtual_ {
    use super::*;

    /// A world of the fake host: its options and the blocks set.
    pub struct World {
        pub id: u64,
        pub options: WorldOptions,
        blocks: RefCell<Vec<(BlockPos, String)>>,
    }

    impl World {
        pub fn new(options: WorldOptions) -> World {
            World {
                id: next_id(),
                options,
                blocks: RefCell::default(),
            }
        }

        pub fn set_block(&self, pos: BlockPos, block: &str) -> Result<(), String> {
            let mut b = self.blocks.borrow_mut();
            b.retain(|(p, _)| *p != pos);
            b.push((pos, block.to_string()));
            Ok(())
        }

        /// Places nothing: the fake host has no data files.
        pub fn load_structure(&self, _: &str, _: BlockPos) -> Result<u32, String> {
            Ok(0)
        }

        pub fn blocks(&self) -> Vec<(BlockPos, String)> {
            self.blocks.borrow().clone()
        }
    }

    pub struct MapImage {
        pub pixels: Vec<u8>,
    }

    impl MapImage {
        pub fn new(pixels: &[u8]) -> MapImage {
            MapImage {
                pixels: pixels.to_vec(),
            }
        }
    }

    fn call(id: PlayerId, v: Virtual) {
        with(|h| h.virtual_calls.push((id, v)));
    }

    /// Sets `in_virtual` of a known player.
    fn set_in(id: PlayerId, inside: bool, v: Virtual) -> Result<(), String> {
        with(|h| {
            let p = h.players.get_mut(&id).ok_or("unknown player")?;
            p.in_virtual = inside;
            h.virtual_calls.push((id, v));
            Ok(())
        })
    }

    pub fn enter(id: PlayerId, w: &World, at: Position, commands: &[String]) -> Result<(), String> {
        let world = w.id;
        let commands = commands.to_vec();
        set_in(
            id,
            true,
            Virtual::Enter {
                world,
                at,
                commands,
            },
        )
    }

    pub fn teleport(id: PlayerId, at: Position) -> u32 {
        let t = u32::try_from(next_id()).unwrap_or(u32::MAX);
        call(id, Virtual::Teleport(at, t));
        t
    }

    pub fn show_map(id: PlayerId, _: &MapImage, hand: Hand) {
        call(id, Virtual::ShowMap(hand));
    }

    pub fn clear_inventory(id: PlayerId) {
        call(id, Virtual::ClearInventory);
    }

    pub fn set_xp(id: PlayerId, bar: f32, level: i32) {
        call(id, Virtual::Xp(bar, level));
    }

    pub fn set_time(id: PlayerId, ticks: i64) {
        call(id, Virtual::Time(ticks));
    }

    pub fn set_game_mode(id: PlayerId, mode: GameMode) {
        call(id, Virtual::GameMode(mode));
    }

    pub fn set_flying(id: PlayerId, allow: bool, flying: bool) {
        call(id, Virtual::Flying(allow, flying));
    }

    pub fn release(id: PlayerId) -> Result<(), String> {
        set_in(id, false, Virtual::Release)
    }
}

pub mod services {
    use super::*;

    pub async fn call(
        service: String,
        method: String,
        payload: Vec<u8>,
        _: CallOptions,
    ) -> Result<Vec<u8>, ServiceError> {
        if payload.len() > 256 * 1024 {
            return Err(ServiceError::TooLarge);
        }
        if with(|h| h.unavailable.contains(&service)) {
            return Err(ServiceError::Unavailable);
        }
        with(|h| h.service_calls.push((service.clone(), method.clone())));
        // The handler runs outside the borrow so it may use the fake host.
        let handler = with(|h| h.services.remove(&service));
        let Some((r, handler)) = handler else {
            return Err(ServiceError::Unavailable);
        };
        let out = handler(&method, payload);
        with(|h| h.services.insert(service, (r, handler)));
        out
    }

    pub fn lookup(service: &str) -> Option<ServiceRef> {
        with(|h| {
            if h.unavailable.contains(service) {
                return None;
            }
            h.services.get(service).map(|(r, _)| r.clone())
        })
    }

    pub fn set_available(service: &str, available: bool) -> Result<(), String> {
        with(|h| {
            if available {
                h.unavailable.remove(service);
            } else {
                h.unavailable.insert(service.to_string());
            }
        });
        Ok(())
    }
}

pub mod permissions {
    use super::*;

    pub fn has(id: PlayerId, node: &str, at: &QueryContext) -> bool {
        with(|h| {
            if let Some(v) = h.permissions.get(&(id, node.to_string())) {
                return *v;
            }
            let Some(set) = h.permission_sets.get(&id) else {
                return false;
            };
            let entries: Vec<_> = set.entries.iter().map(perm_entry).collect();
            let layers = perms::Layers {
                provider: &entries,
                ..perms::Layers::default()
            };
            perms::resolve(layers, node, &query_levels(h, id, at)).is_some_and(|d| d.value)
        })
    }

    pub async fn has_offline(
        id: Uuid,
        node: String,
        _: QueryContext,
    ) -> Result<bool, ServiceError> {
        with(|h| {
            let p = h
                .players
                .values()
                .find(|p| p.profile.id == id)
                .map(|p| p.id);
            Ok(p.and_then(|p| h.permissions.get(&(p, node)).copied())
                .unwrap_or(false))
        })
    }

    pub fn set(id: PlayerId, node: &str, value: Option<bool>, _: &Context) -> Result<(), String> {
        with(|h| match value {
            Some(v) => h.permissions.insert((id, node.to_string()), v),
            None => h.permissions.remove(&(id, node.to_string())),
        });
        Ok(())
    }

    pub fn replace(id: PlayerId, entries: &PermissionSet) -> Result<(), String> {
        with(|h| {
            h.replaced.push((id, entries.clone()));
            h.permission_sets.insert(id, entries.clone());
        });
        Ok(())
    }
}

pub mod bus {
    use super::*;

    pub fn publish(topic: &str, payload: &[u8]) -> Result<(), String> {
        if payload.len() > 64 * 1024 {
            return Err("payload over 64 KB".into());
        }
        with(|h| h.published.push((topic.to_string(), payload.to_vec())));
        Ok(())
    }
}

pub mod admin {
    use super::*;

    fn push(name: &str, v: f64) -> Result<(), String> {
        with(|h| h.metrics.push((name.to_string(), v)));
        Ok(())
    }

    pub fn counter_add(name: &str, value: u64, _: &[(String, String)]) -> Result<(), String> {
        #[allow(clippy::cast_precision_loss)]
        push(name, value as f64)
    }

    pub fn gauge_set(name: &str, value: f64, _: &[(String, String)]) -> Result<(), String> {
        push(name, value)
    }

    pub fn histogram_record(name: &str, value: f64, _: &[(String, String)]) -> Result<(), String> {
        push(name, value)
    }
}

pub mod placeholders {
    use super::*;
    use crate::bindings::pumbo::prox::placeholders::ResolveError;
    use crate::bindings::pumbo::prox::types::TextTemplate;

    pub fn set(
        key: &str,
        player: Option<PlayerId>,
        value: &Text,
        ctx: &Context,
    ) -> Result<(), String> {
        with(|h| {
            h.placeholders
                .insert((key.to_string(), player, ctx_key(ctx)), value.clone())
        });
        Ok(())
    }

    pub fn clear(key: &str, player: Option<PlayerId>, ctx: &Context) {
        with(|h| {
            h.placeholders
                .remove(&(key.to_string(), player, ctx_key(ctx)))
        });
    }

    pub fn invalidate(_: &str, _: Option<PlayerId>) {}

    /// Arguments only; the fake host knows no placeholders.
    pub async fn resolve(
        t: TextTemplate,
        _: Option<PlayerId>,
        _: QueryContext,
    ) -> Result<Text, ResolveError> {
        Ok(Text::Mini(render(&Text::Template(t))))
    }
}

pub mod scheduler {
    use super::*;

    pub fn after(ms: u64) -> u64 {
        let id = next_id();
        with(|h| h.timers.insert(id, (ms, false)));
        id
    }

    pub fn every(ms: u64) -> u64 {
        let id = next_id();
        with(|h| h.timers.insert(id, (ms, true)));
        id
    }

    pub fn cancel(timer: u64) {
        with(|h| h.timers.remove(&timer));
    }

    /// Returns at once.
    pub async fn sleep(_: u64) {}
}

pub mod messaging {
    use super::*;

    pub fn subscribe(channel: &str) {
        with(|h| h.channels.insert(channel.to_string()));
    }

    pub fn send(id: PlayerId, channel: &str, data: &[u8], to: Side) -> bool {
        record(
            id,
            Sent::PluginMessage(channel.into(), data.to_vec(), to == Side::Backend),
        );
        true
    }
}

pub mod crypto {
    use crate::bindings::pumbo::prox::crypto::Argon2Params;

    /// Not a real hash: `fake$<password>`.
    pub async fn argon2id_hash(password: String, _: Argon2Params) -> Result<String, String> {
        Ok(format!("fake${password}"))
    }

    pub async fn argon2id_verify(password: String, phc: String) -> bool {
        phc == format!("fake${password}")
    }

    pub async fn bcrypt_verify(password: String, hash: String) -> bool {
        hash == format!("fake${password}")
    }
}

pub mod log {
    use super::*;

    pub fn write(level: Level, message: &str) {
        with(|h| h.logs.push((level, message.to_string())));
    }
}

pub mod http {
    use super::*;

    pub async fn fetch(req: Request) -> Result<Response, HttpError> {
        let handler = with(|h| h.http.take());
        let Some(handler) = handler else {
            return Err(HttpError::NotAllowed);
        };
        let out = handler(req);
        with(|h| h.http = Some(handler));
        out
    }
}
