//! A fake host for `cargo test` without WASM (plan §4.6): player table,
//! recorded commands, permissions, services, placeholders, bus, config
//! files and the virtual world (calls recorded, [`virtual_calls`]). State is per thread, so every test has its own host; call
//! [`reset`] at the start of a test.
//!
//! ```ignore
//! pumbo_sdk::testing::reset();
//! let p = pumbo_sdk::testing::add_player("Steve", Some("lobby"));
//! let plugin = MyPlugin::default();
//! pumbo_sdk::testing::block_on(plugin.on_command(command(p, "hello", &[])));
//! assert_eq!(pumbo_sdk::testing::messages(p), ["Hello!"]);
//! ```

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use crate::bindings::exports::pumbo::prox::events::{CommandEvent, ServiceCall};
use crate::bindings::pumbo::prox::commands::CommandSpec;
use crate::bindings::pumbo::prox::http::{HttpError, Request, Response};
use crate::bindings::pumbo::prox::log::Level;
use crate::bindings::pumbo::prox::messaging::Side;
use crate::bindings::pumbo::prox::permissions::PermissionSet;
use crate::bindings::pumbo::prox::servers::ServerInfo;
use crate::bindings::pumbo::prox::services::{CallOptions, CallReject, ServiceError, ServiceRef};
use crate::bindings::pumbo::prox::types::{
    ClientSettings, Connection, Context, PlayerContext, PlayerId, PlayerInfo, Profile, Property,
    QueryContext, Route, Text, TitleTimes, Uuid,
};
use crate::bindings::pumbo::prox::virtual_::{BlockPos, GameMode, Hand, Position, WorldOptions};
use pumbo_contracts::permissions as perms;

/// What the plugin sent to a player.
#[derive(Debug, Clone, PartialEq)]
pub enum Sent {
    Message(Text),
    ActionBar(Text),
    Title(Text, Text),
    ClearTitle,
    Sound(String),
    TabHeaderFooter(Text, Text),
    Kick(Text),
    SetProperty(Property),
    RemoveProperty(String),
    PluginMessage(String, Vec<u8>, bool),
    BarShown(u64),
    BarHidden(u64),
}

/// What the plugin asked of the virtual world for a player.
#[derive(Debug, Clone, PartialEq)]
pub enum Virtual {
    /// Into the world with this id ([`backend::virtual_::World::id`]).
    Enter {
        world: u64,
        at: Position,
        commands: Vec<String>,
    },
    /// With the ID the confirmation would carry.
    Teleport(Position, u32),
    ShowMap(Hand),
    ClearInventory,
    Xp(f32, i32),
    Time(i64),
    GameMode(GameMode),
    Flying(bool, bool),
    Release,
}

type ServiceHandler = Box<dyn Fn(&str, Vec<u8>) -> Result<Vec<u8>, ServiceError>>;
type HttpHandler = Box<dyn Fn(Request) -> Result<Response, HttpError>>;

#[derive(Default)]
pub struct MockHost {
    pub players: BTreeMap<PlayerId, PlayerInfo>,
    pub servers: Vec<ServerInfo>,
    pub sent: Vec<(PlayerId, Sent)>,
    pub commands: Vec<CommandSpec>,
    /// (player, node) → value; other nodes are false.
    pub permissions: BTreeMap<(PlayerId, String), bool>,
    pub replaced: Vec<(PlayerId, PermissionSet)>,
    /// The last set from `permissions::replace` per player; `has` resolves
    /// nodes missing from `permissions` on it.
    pub permission_sets: BTreeMap<PlayerId, PermissionSet>,
    services: BTreeMap<String, (ServiceRef, ServiceHandler)>,
    pub service_calls: Vec<(String, String)>,
    pub unavailable: BTreeSet<String>,
    pub published: Vec<(String, Vec<u8>)>,
    /// Push values: (key, player, context) → value.
    pub placeholders: BTreeMap<(String, Option<PlayerId>, String), Text>,
    pub timers: BTreeMap<u64, (u64, bool)>,
    pub logs: Vec<(Level, String)>,
    pub metrics: Vec<(String, f64)>,
    /// Files of the config directory by relative path (`config.yml`,
    /// `servers/survival.yml`, `lang/pl.yml`).
    pub config_files: BTreeMap<String, String>,
    pub released: Vec<PlayerId>,
    pub virtual_calls: Vec<(PlayerId, Virtual)>,
    pub channels: BTreeSet<String>,
    http: Option<HttpHandler>,
    next_id: u64,
}

thread_local! {
    static HOST: RefCell<MockHost> = RefCell::new(MockHost::default());
}

pub fn reset() {
    HOST.with(|h| *h.borrow_mut() = MockHost::default());
}

/// Access to the fake host. Do not call host functions inside `f`.
pub fn with<R>(f: impl FnOnce(&mut MockHost) -> R) -> R {
    HOST.with(|h| f(&mut h.borrow_mut()))
}

/// Runs an async handler to completion.
pub fn block_on<F: Future>(f: F) -> F::Output {
    futures::executor::block_on(f)
}

fn next_id() -> u64 {
    with(|h| {
        h.next_id += 1;
        h.next_id
    })
}

pub fn settings(locale: &str) -> ClientSettings {
    ClientSettings {
        locale: locale.into(),
        view_distance: 10,
        chat_mode: 0,
        chat_colors: true,
        skin_parts: 0x7f,
        main_hand_right: true,
        text_filtering: false,
        server_listing: true,
    }
}

/// Adds an online player and returns its id.
pub fn add_player(name: &str, server: Option<&str>) -> PlayerId {
    let id = next_id();
    let info = PlayerInfo {
        id,
        profile: Profile {
            id: Uuid { high: id, low: id },
            name: name.into(),
            properties: Vec::new(),
        },
        online_mode: false,
        connection: Connection {
            address: "127.0.0.1".into(),
            port: 50000,
            virtual_host: "localhost".into(),
            protocol: 777,
            original_protocol: None,
            route: Route::Direct,
        },
        brand: Some("vanilla".into()),
        settings: None,
        server: server.map(str::to_string),
        context: PlayerContext {
            server: server.map(str::to_string),
            groups: Vec::new(),
        },
        in_virtual: false,
    };
    with(|h| h.players.insert(id, info));
    id
}

pub fn grant(id: PlayerId, node: &str) {
    with(|h| h.permissions.insert((id, node.to_string()), true));
}

pub fn config_file(path: &str, text: &str) {
    with(|h| h.config_files.insert(path.to_string(), text.to_string()));
}

/// A provider of a service: `handler(method, payload)`.
pub fn provide(
    service: &str,
    major: u16,
    minor: u16,
    handler: impl Fn(&str, Vec<u8>) -> Result<Vec<u8>, ServiceError> + 'static,
) {
    let r = ServiceRef {
        name: service.into(),
        major,
        minor,
    };
    with(|h| {
        h.services
            .insert(service.to_string(), (r, Box::new(handler)))
    });
}

pub fn on_http(handler: impl Fn(Request) -> Result<Response, HttpError> + 'static) {
    with(|h| h.http = Some(Box::new(handler)));
}

/// What a player got, in order.
pub fn sent_to(id: PlayerId) -> Vec<Sent> {
    with(|h| {
        h.sent
            .iter()
            .filter(|(p, _)| *p == id)
            .map(|(_, s)| s.clone())
            .collect()
    })
}

/// What the plugin asked of the virtual world for a player, in order.
pub fn virtual_calls(id: PlayerId) -> Vec<Virtual> {
    with(|h| {
        h.virtual_calls
            .iter()
            .filter(|(p, _)| *p == id)
            .map(|(_, v)| v.clone())
            .collect()
    })
}

/// Plain view of the messages a player got (templates with arguments filled in).
pub fn messages(id: PlayerId) -> Vec<String> {
    sent_to(id)
        .into_iter()
        .filter_map(|s| match s {
            Sent::Message(t) => Some(render(&t)),
            _ => None,
        })
        .collect()
}

/// Text as the fake host shows it: templates with arguments, tags as written.
pub fn render(t: &Text) -> String {
    match t {
        Text::Plain(s) | Text::Legacy(s) | Text::Mini(s) | Text::Json(s) => s.clone(),
        Text::Template(t) => {
            let mut s = t.mini.clone();
            for (k, v) in &t.args {
                s = s.replace(&format!("{{{k}}}"), v);
            }
            s
        }
    }
}

/// A command event as the host would send it.
pub fn command(player: PlayerId, name: &str, args: &[&str]) -> CommandEvent {
    CommandEvent {
        player: Some(player),
        name: name.into(),
        args: args.iter().map(|a| a.to_string()).collect(),
    }
}

/// A service call as the host would send it.
pub fn service_call(service: &str, major: u16, method: &str, payload: Vec<u8>) -> ServiceCall {
    ServiceCall {
        service: service.into(),
        major,
        minor: 0,
        method: method.into(),
        payload,
        caller: "test".into(),
        player: None,
        ctx: 1,
        deadline_ms: 1000,
    }
}

fn record(id: PlayerId, s: Sent) {
    with(|h| h.sent.push((id, s)));
}

/// Levels of a query, as the host builds them.
fn query_levels(h: &MockHost, id: PlayerId, at: &QueryContext) -> Vec<perms::PermContext> {
    match at {
        QueryContext::Current => match h.players.get(&id) {
            Some(p) if !p.in_virtual => {
                perms::levels(p.context.server.as_deref(), &p.context.groups)
            }
            _ => perms::levels(None, &[]),
        },
        QueryContext::Global => perms::levels(None, &[]),
        QueryContext::Group(g) => vec![perms::PermContext::group(g), perms::PermContext::Global],
        QueryContext::Server(s) => {
            let groups = h
                .servers
                .iter()
                .find(|i| i.name.eq_ignore_ascii_case(s))
                .map(|i| i.groups.clone())
                .unwrap_or_default();
            perms::levels(Some(s), &groups)
        }
    }
}

fn perm_entry(e: &crate::PermissionEntry) -> perms::PermissionEntry {
    perms::PermissionEntry {
        node: e.node.clone(),
        value: e.value,
        context: match &e.context {
            Context::Global => perms::PermContext::Global,
            Context::Group(g) => perms::PermContext::group(g),
            Context::Server(s) => perms::PermContext::server(s),
        },
    }
}

fn ctx_key(c: &Context) -> String {
    match c {
        Context::Global => "global".into(),
        Context::Group(g) => format!("group={g}"),
        Context::Server(s) => format!("server={s}"),
    }
}

/// The same functions as the WASM bindings, backed by [`MockHost`].
pub mod backend;

/// Default reply of an unknown service method (for provider tests).
pub fn unknown_method() -> CallReject {
    CallReject::UnknownMethod
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::virtual_world as v;

    #[test]
    fn replace_feeds_has() {
        use crate::{PermissionEntry, PermissionSet};
        use backend::permissions::{has, replace, set};
        reset();
        let id = add_player("Steve", Some("survival"));
        let entry = |node: &str, value: bool, context: Context| PermissionEntry {
            node: node.into(),
            value,
            context,
        };
        let entries = vec![
            entry("pumbo.bans.*", true, Context::Global),
            entry("pumbo.bans.ban", false, Context::Server("survival".into())),
        ];
        replace(id, &PermissionSet { entries }).unwrap();
        assert!(has(id, "pumbo.bans.kick", &QueryContext::Current));
        assert!(!has(id, "pumbo.bans.ban", &QueryContext::Current));
        assert!(has(id, "pumbo.bans.ban", &QueryContext::Global));
        assert!(!has(id, "pumbo.perms.user", &QueryContext::Current));
        set(id, "pumbo.bans.ban", Some(true), &Context::Global).unwrap();
        assert!(has(id, "pumbo.bans.ban", &QueryContext::Current));
        assert_eq!(with(|h| h.replaced.len()), 1);
    }

    /// A gate written as for the host, run against the fake virtual world.
    #[test]
    fn virtual_world_calls_are_recorded() {
        reset();
        let id = add_player("Steve", None);
        let w = v::World::new(v::WorldOptions {
            time: 6000,
            light: 15,
            game_mode: v::GameMode::Adventure,
            view_distance: 2,
        });
        w.set_block(v::BlockPos { x: 0, y: 64, z: 0 }, "minecraft:barrier")
            .unwrap();
        let at = v::Position {
            x: 0.5,
            y: 65.0,
            z: 0.5,
            yaw: 0.0,
            pitch: 0.0,
        };
        v::enter(id, &w, at, &["login".to_string()]).unwrap();
        assert!(crate::players::get(id).unwrap().in_virtual);
        let t = v::teleport(id, at);
        v::show_map(id, &v::MapImage::new(&[0; 16]), v::Hand::Main);
        v::release(id).unwrap();
        assert!(!crate::players::get(id).unwrap().in_virtual);
        assert_eq!(
            virtual_calls(id),
            [
                Virtual::Enter {
                    world: w.id,
                    at,
                    commands: vec!["login".into()],
                },
                Virtual::Teleport(at, t),
                Virtual::ShowMap(v::Hand::Main),
                Virtual::Release,
            ]
        );
        assert_eq!(w.blocks().len(), 1);
        assert!(v::enter(id + 1, &w, at, &[]).is_err());
    }
}
