//! The umbrella command `/pumbo` of a plugin and its admin actions.

use std::sync::Arc;

use pumbo_text::Component;
use pumbo_text::template::escape_mini;

use super::{BRAND, COMMAND, STANDARD, reply, text_of};
use crate::HostInner;
use crate::actor::{PluginSlot, Status};
use crate::commands::{self, CommandOutcome, CommandSender};
use crate::manifest::Manifest;
use crate::wit::admin::Actor;
use crate::wit::events::CommandEvent;

/// The plugin of `/pumbo<short-name>` or of its `short-alias` (`/pf`).
pub(crate) fn umbrella_manifest<'a>(host: &'a HostInner, root: &str) -> Option<&'a Manifest> {
    host.plugins.values().map(|p| &p.manifest).find(|m| {
        m.short_alias.as_deref() == Some(root)
            || root
                .strip_prefix("pumbo")
                .is_some_and(|s| m.short_name.as_deref() == Some(s))
    })
}

/// `/pumbo …` and `/pumbo<short-name> …` (plan §6.6.1).
pub(crate) fn umbrella(
    host: &Arc<HostInner>,
    sender: CommandSender,
    root: &str,
    args: &[String],
) -> Option<CommandOutcome> {
    // `/pumbo` is only the list of plugins (arguments are ignored); proxy
    // admin commands live under `/prox` ([`proxy_admin`]), plugin commands
    // under their own names.
    let (short, rest): (Option<String>, &[String]) = if root == "pumbo" {
        (None, &[])
    } else {
        let m = umbrella_manifest(host, root)?;
        (m.short_name.clone(), args)
    };
    let can = |node: &str| match sender {
        CommandSender::Console => true,
        CommandSender::Player(id) => host.has(id, node, &host.player_levels(id)),
    };
    let denied = || CommandOutcome::Refused(host.message(&host.cfg.plugins.messages.no_permission));
    let Some(short) = short else {
        if !can("pumbo.proxy.plugins") {
            return Some(denied());
        }
        let mut lines = vec![format!(
            "<{BRAND}><b>PumboProx</b></{BRAND}> <white>{}</white> <dark_gray>·</dark_gray> <gray>plugins",
            env!("CARGO_PKG_VERSION")
        )];
        for s in host.plugins.values() {
            let m = &s.manifest;
            let row = format!(
                "<{COMMAND}>{}</{COMMAND}> <white>{}</white> <dark_gray>{}",
                escape_mini(&s.id),
                escape_mini(&m.version),
                escape_mini(&s.status_text())
            );
            // A click types the plugin's help command; hovering names it.
            lines.push(match &m.short_name {
                Some(short) => {
                    let cmd = m
                        .short_alias
                        .as_ref()
                        .map_or(format!("/pumbo{short}"), |a| format!("/{a}"));
                    format!(
                        "<click:run_command:'{cmd} help'><hover:show_text:'<gray>Help: <{COMMAND}>{cmd} help'>{row}</hover></click>"
                    )
                }
                None => row,
            });
        }
        for f in &host.failed {
            let (id, version) = f.manifest.as_ref().map_or((f.file.as_str(), "?"), |m| {
                (m.id.as_str(), m.version.as_str())
            });
            lines.push(format!(
                "<s>{}</s> {} <muted>{}",
                escape_mini(id),
                escape_mini(version),
                escape_mini(&format!("{:?}", Status::Failed(f.reason.clone())))
            ));
        }
        return Some(reply(host, lines));
    };
    let slot = host
        .plugins
        .values()
        .find(|p| p.manifest.short_name.as_deref() == Some(short.as_str()))?
        .clone();
    let sub = match rest.first() {
        Some(s) => s.to_ascii_lowercase(),
        // The plugin's own paged help (`help` under its short-name), like `/lp`.
        None if host.commands.umbrella(&short, "help").is_some() => "help".to_string(),
        None => {
            let mut lines = vec![format!(
                "<{BRAND}><b>{}</b></{BRAND}> <white>{}</white>   <{COMMAND}>/pumbo{}",
                escape_mini(&slot.id),
                escape_mini(&slot.manifest.version),
                escape_mini(&short)
            )];
            let mut names: Vec<String> = STANDARD.iter().map(|s| s.to_string()).collect();
            if let Some(d) = slot.description() {
                names.extend(d.actions.iter().map(|a| a.name.clone()));
            }
            names.extend(
                host.commands
                    .umbrella_of(&short)
                    .iter()
                    .map(|e| e.spec.name.clone()),
            );
            lines.extend(names.iter().map(|n| {
                let n = escape_mini(n);
                format!(
                    "<click:suggest_command:'/pumbo{short} {n} '><hover:show_text:'<{COMMAND}>/pumbo{short} {n}'><{COMMAND}>{n}"
                )
            }));
            return Some(reply(host, lines));
        }
    };
    let params = rest.get(1..).unwrap_or_default().to_vec();
    if STANDARD.contains(&sub.as_str()) {
        if !can(&format!("pumbo.{short}.{sub}")) {
            return Some(denied());
        }
        return Some(match sub.as_str() {
            "version" => reply(
                host,
                vec![format!(
                    "<p>{} <s>{}</s> <muted>{}",
                    escape_mini(&slot.id),
                    escape_mini(&slot.manifest.version),
                    escape_mini(&slot.status_text())
                )],
            ),
            "reload" => {
                if let Err(e) = host.validate_config(&slot) {
                    return Some(CommandOutcome::Refused(pumbo_text::parse_mini(&format!(
                        "<red>Config not reloaded: {}",
                        escape_mini(&e)
                    ))));
                }
                admin_action(host, &slot, sender, "reload", Vec::new())
            }
            _ => admin_action(host, &slot, sender, &sub, Vec::new()),
        });
    }
    if let Some(action) = slot
        .description()
        .and_then(|d| d.actions.iter().find(|a| a.name == sub).cloned())
    {
        if !can(&action.permission) {
            return Some(denied());
        }
        let required = action.params.iter().filter(|p| p.required).count();
        if params.len() < required {
            let usage: Vec<String> = action
                .params
                .iter()
                .map(|p| {
                    if p.required {
                        format!("<{}>", p.name)
                    } else {
                        format!("[{}]", p.name)
                    }
                })
                .collect();
            return Some(reply(
                host,
                vec![escape_mini(&format!(
                    "/pumbo{short} {sub} {}",
                    usage.join(" ")
                ))],
            ));
        }
        let mut named: Vec<(String, String)> = action
            .params
            .iter()
            .zip(params.iter())
            .map(|(p, v)| (p.name.clone(), v.clone()))
            .collect();
        if let (Some(last), true) = (action.params.last(), params.len() > action.params.len()) {
            // The last parameter takes the rest of the line (reasons, messages).
            let tail = params
                .get(action.params.len() - 1..)
                .unwrap_or_default()
                .join(" ");
            if let Some(entry) = named.iter_mut().find(|(n, _)| *n == last.name) {
                entry.1 = tail;
            }
        }
        if action.sensitive {
            tracing::info!(plugin = %slot.id, "/pumbo{short} {sub} (arguments hidden)");
        }
        return Some(admin_action(host, &slot, sender, &sub, named));
    }
    if let Some(entry) = host.commands.umbrella(&short, &sub) {
        match commands::allowed(host, &slot, &entry, sender) {
            Ok(()) => {}
            Err(commands::Denied::NoPermission) => return Some(denied()),
            // Like a command that does not exist for this sender.
            Err(commands::Denied::Hidden) => return Some(unknown_subcommand(host, &sub)),
        }
        let event = CommandEvent {
            player: match sender {
                CommandSender::Player(id) => Some(id),
                CommandSender::Console => None,
            },
            name: entry.spec.name.clone(),
            args: params,
        };
        let job = crate::actor::job(move |acc, g| {
            Box::pin(async move {
                let _ = g.call_on_command(acc, event).await;
            })
        });
        return Some(match slot.submit(job) {
            Ok(()) => CommandOutcome::Handled,
            Err(_) => CommandOutcome::Refused(
                host.message(&host.cfg.plugins.messages.command_unavailable),
            ),
        });
    }
    Some(unknown_subcommand(host, &sub))
}

fn unknown_subcommand(host: &HostInner, sub: &str) -> CommandOutcome {
    reply(
        host,
        vec![format!("<red>Unknown subcommand {}", escape_mini(sub))],
    )
}

/// Runs an admin action; the answer goes to the sender when it arrives.
fn admin_action(
    host: &Arc<HostInner>,
    slot: &Arc<PluginSlot>,
    sender: CommandSender,
    action: &str,
    args: Vec<(String, String)>,
) -> CommandOutcome {
    if slot.status() != Status::Running {
        return CommandOutcome::Refused(
            host.message(&host.cfg.plugins.messages.command_unavailable),
        );
    }
    let by = match sender {
        CommandSender::Console => Actor::Console,
        CommandSender::Player(id) => Actor::Player(id),
    };
    let (h, s, a) = (Arc::clone(host), Arc::clone(slot), action.to_string());
    tokio::spawn(async move {
        let deadline = std::time::Duration::from_secs(30);
        let r = s
            .call(
                std::time::Duration::from_secs(5),
                deadline,
                move |acc, g| {
                    Box::pin(async move { g.call_on_admin_action(acc, a, args, by).await })
                },
            )
            .await;
        let text = match r {
            Ok(Ok(t)) | Ok(Err(t)) => text_of(&h, &t),
            Err(e) => pumbo_text::parse_mini(&format!("<red>{}", escape_mini(&e.to_string()))),
        };
        tell(&h, sender, &s.id, text);
    });
    CommandOutcome::Handled
}

/// A late answer to a command: a message to the player or a console log line.
pub(super) fn tell(host: &HostInner, sender: CommandSender, plugin: &str, text: Component) {
    match sender {
        CommandSender::Player(id) => host
            .bridge
            .send(id, crate::bridge::PlayerCommand::Message(text)),
        CommandSender::Console => tracing::info!(plugin = %plugin, "{}", text.plain_text()),
    }
}
