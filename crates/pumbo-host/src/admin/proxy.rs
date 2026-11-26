//! The proxy's own commands: plugin reload, load and unload, and debug.

use std::pin::Pin;
use std::sync::Arc;

use pumbo_text::template::escape_mini;

use super::umbrella::tell;
use super::{op_rule, reply};
use crate::HostInner;
use crate::actor::{Control, Status};
use crate::commands::{self, CommandOutcome, CommandSender};

/// What [`plugin_op`] does to a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PluginAction {
    Reload,
    Load,
    Unload,
}

impl PluginAction {
    fn name(self) -> &'static str {
        match self {
            Self::Reload => "reload",
            Self::Load => "load",
            Self::Unload => "unload",
        }
    }
}

/// Why [`plugin_op`] did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PluginOpError {
    /// No plugin has this id.
    Unknown,
    /// A load of a plugin that runs or is starting.
    Loaded,
}

/// The end of [`plugin_op`]: the manifest changes that wait for a restart,
/// or why the plugin did not reload, load or unload.
type PluginDone = Pin<Box<dyn Future<Output = Result<Option<String>, String>> + Send>>;

/// Reloads, loads or unloads plugin `id`; `by` is named in the log. The
/// future ends when the instance runs or is down, with the manifest changes
/// that apply only after a restart of the proxy. While a gate is unloaded it
/// denies, and a player it holds is kicked, never let through (plan §4.4
/// item 8).
fn plugin_op(
    host: &Arc<HostInner>,
    id: &str,
    action: PluginAction,
    by: CommandSender,
) -> Result<PluginDone, PluginOpError> {
    let Some(slot) = host.plugins.get(id).cloned() else {
        return Err(PluginOpError::Unknown);
    };
    if action == PluginAction::Load && slot.status().is_coming() {
        return Err(PluginOpError::Loaded);
    }
    let name = action.name();
    tracing::info!(plugin = %slot.id, by = %commands::sender_name(host, by), "plugin {name}");
    let reply = slot.ask(if action == PluginAction::Unload {
        Control::Unload
    } else {
        Control::Reload
    });
    Ok(Box::pin(async move {
        let r = reply.await;
        let restart = slot.restart.lock().ok().and_then(|r| r.clone());
        r.map(|()| restart)
    }))
}

/// `/pumbo proxy plugin reload|unload|load <id>`. The answer comes when the
/// instance runs or is down.
fn plugin_command(host: &Arc<HostInner>, sender: CommandSender, rest: &[String]) -> CommandOutcome {
    let action = rest
        .get(1)
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let op = match action.as_str() {
        "reload" => Some(PluginAction::Reload),
        "unload" => Some(PluginAction::Unload),
        "load" => Some(PluginAction::Load),
        _ => None,
    };
    let (Some(id), Some(op)) = (rest.get(2), op) else {
        return reply(
            host,
            vec![escape_mini("/prox plugins reload|unload|load <id>")],
        );
    };
    let done = match plugin_op(host, id, op, sender) {
        Ok(done) => done,
        Err(PluginOpError::Unknown) => {
            return reply(
                host,
                vec![format!("<red>Unknown plugin {}", escape_mini(id))],
            );
        }
        Err(PluginOpError::Loaded) => {
            return reply(host, vec![format!("{} is loaded", escape_mini(id))]);
        }
    };
    let (h, id) = (Arc::clone(host), id.clone());
    tokio::spawn(async move {
        let line = match done.await {
            Ok(Some(changes)) => format!(
                "<p>{} {action}ed, <warn>restart the proxy to apply the new manifest ({})",
                escape_mini(&id),
                escape_mini(&changes)
            ),
            Ok(None) => format!("<p>{} {action}ed", escape_mini(&id)),
            Err(e) => format!(
                "<red>{} not {action}ed: {}",
                escape_mini(&id),
                escape_mini(&e)
            ),
        };
        tell(&h, sender, &id, h.message(&line));
    });
    CommandOutcome::Handled
}

/// `/prox plugins reload|load|unload <id>` (`plugin …`) and `/prox debug
/// perms|services` (`perms …`, `services`) of the proxy.
pub(crate) fn proxy_admin(
    host: &Arc<HostInner>,
    sender: CommandSender,
    args: &[String],
) -> CommandOutcome {
    let can = |node: &str| match sender {
        CommandSender::Console => true,
        CommandSender::Player(id) => host.has(id, node, &host.player_levels(id)),
    };
    proxy_command(host, sender, args, &can)
}

pub(crate) fn proxy_command(
    host: &Arc<HostInner>,
    sender: CommandSender,
    rest: &[String],
    can: &dyn Fn(&str) -> bool,
) -> CommandOutcome {
    let sub = rest.first().map(String::as_str).unwrap_or_default();
    match sub {
        "services" if can("pumbo.proxy.debug") => {
            let mut lines = vec!["<p>Services:".to_string()];
            for slot in host.plugins.values() {
                for p in &slot.manifest.provides {
                    let up = slot.status() == Status::Running;
                    lines.push(format!(
                        "<s>{}@{}</s> by {} <muted>{}",
                        escape_mini(&p.service),
                        escape_mini(&p.version),
                        escape_mini(&slot.id),
                        if up { "available" } else { "unavailable" }
                    ));
                }
                for u in &slot.manifest.uses {
                    let active = host.service_lookup(slot, &u.service).is_some();
                    lines.push(format!(
                        "<muted>{} uses {}@{}: {}",
                        escape_mini(&slot.id),
                        escape_mini(&u.service),
                        escape_mini(&u.version),
                        if active { "active" } else { "inactive" }
                    ));
                }
            }
            reply(host, lines)
        }
        "perms" if can("pumbo.proxy.debug") => match rest.get(1).map(String::as_str) {
            Some("list") => {
                let mut lines = vec!["<p>Permission nodes:".to_string()];
                for slot in host.plugins.values() {
                    for p in &slot.manifest.permissions {
                        lines.push(format!(
                            "<s>{}</s> <muted>{}{}",
                            escape_mini(&p.node),
                            escape_mini(&p.description),
                            if p.default { " (default)" } else { "" }
                        ));
                    }
                }
                reply(host, lines)
            }
            Some("check") => {
                let (Some(name), Some(node)) = (rest.get(2), rest.get(3)) else {
                    return reply(
                        host,
                        vec![escape_mini(
                            "/prox debug perms check <player> <node> [server]",
                        )],
                    );
                };
                let Some(p) = host.players.read().ok().and_then(|ps| {
                    ps.values()
                        .find(|p| p.profile.name.eq_ignore_ascii_case(name))
                        .cloned()
                }) else {
                    return reply(
                        host,
                        vec![format!("<red>Unknown player {}", escape_mini(name))],
                    );
                };
                let lv = match rest.get(4) {
                    Some(s) => crate::permissions::levels(Some(s), &host.cfg.groups_of(s)),
                    None => host.player_levels(p.id),
                };
                let exact = crate::EXACT_ONLY.contains(&node.to_ascii_lowercase().as_str());
                let decision = if exact {
                    host.perms.decide_exact(p.id, node, &lv)
                } else {
                    host.perms.decide(p.id, node, &lv)
                };
                let line = match decision {
                    // What `/prox` enforces for the operator-level nodes.
                    Some(d) if exact => format!(
                        "{} = {} <muted>({} in {:?}, {:?}; only an exact entry grants it{})",
                        escape_mini(node),
                        d.value,
                        escape_mini(&d.entry.node),
                        d.entry.context,
                        d.layer,
                        op_rule(node)
                    ),
                    None if exact => format!(
                        "{} = operators only <muted>(no exact entry; * and pumbo.proxy.* do not grant it{})",
                        escape_mini(node),
                        op_rule(node)
                    ),
                    Some(d) => format!(
                        "{} = {} <muted>({} in {:?}, {:?})",
                        escape_mini(node),
                        d.value,
                        escape_mini(&d.entry.node),
                        d.entry.context,
                        d.layer
                    ),
                    // Namespaced nodes are the servers': without an entry
                    // none is sent and the server decides (operators too).
                    None if node.contains(':') => format!(
                        "{} = not set <muted>(no entry: the server decides, e.g. by its ops.json)",
                        escape_mini(node)
                    ),
                    None => format!(
                        "{} = {} <muted>(no entry, default)",
                        escape_mini(node),
                        host.declared_default(node)
                    ),
                };
                reply(host, vec![line])
            }
            _ => reply(
                host,
                vec![escape_mini(
                    "/prox debug perms list | check <player> <node> [server]",
                )],
            ),
        },
        "plugin" if can("pumbo.proxy.plugins.manage") => plugin_command(host, sender, rest),
        "services" | "perms" | "plugin" => {
            CommandOutcome::Refused(host.message(&host.cfg.plugins.messages.no_permission))
        }
        _ => reply(
            host,
            vec![escape_mini(
                "/prox debug services | perms list | perms check <player> <node> [server]",
            )],
        ),
    }
}
