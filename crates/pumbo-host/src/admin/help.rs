//! The help pages of the host, in the look of the plugins' help.

use pumbo_common::rich::{char_width, text_width};
use pumbo_text::Component;
use pumbo_text::template::escape_mini;

use super::{BRAND, COMMAND};

/// One line of a host help page (`/prox`).
#[derive(Debug, Clone, Copy)]
pub struct HelpEntry {
    /// The command as typed, without arguments: `/prox plugin`.
    pub command: &'static str,
    /// `<required>`, `[optional]`, other words as typed.
    pub args: &'static str,
    /// A few words for the help line (cut to the chat width).
    pub summary: &'static str,
    /// More for the tooltip: what it does, an example; `\n` starts a line.
    pub details: &'static str,
    /// `None`: everyone who sees the page.
    pub permission: Option<&'static str>,
}

/// What a help page belongs to: `PumboProx 0.1.1 · Servers   /prox server`.
#[derive(Debug, Clone, Copy)]
pub struct HelpHeader<'a> {
    pub title: &'a str,
    pub version: &'a str,
    pub section: &'a str,
    /// Entries under it are listed without it.
    pub root: &'a str,
    /// The command that shows this help; the page arrows run it with a number.
    pub help_command: &'a str,
}

/// Entries on one chat page of a help.
pub const HELP_PER_PAGE: usize = 8;

/// Chat width in pixels (default chat settings), as in `pumbo_common::rich`.
const CHAT_WIDTH: u32 = 320;
/// Space between a command and its description, in pixels.
const GAP: u32 = 12;
/// Commands wider than this never set the description column.
const COLUMN_MAX: u32 = 180;

/// `text` cut to `px` pixels, with `...` when something was cut.
fn cut(text: &str, px: u32) -> String {
    if text_width(text, false) <= px {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = text_width("...", false);
    for c in text.chars() {
        used += char_width(c, false);
        if used > px {
            break;
        }
        out.push(c);
    }
    format!("{}...", out.trim_end())
}

/// Spaces `px` pixels wide as text tags: [`pumbo_common::rich::pad`], with
/// the bold spaces in `<b>`.
pub fn pad(px: u32) -> String {
    pumbo_common::rich::pad(px)
        .segments
        .iter()
        .map(|s| {
            if s.style.bold {
                format!("<b>{}</b>", s.text)
            } else {
                s.text.clone()
            }
        })
        .collect()
}

/// `/send <player>` coloured like `pumbo_common::style::syntax`.
fn syntax(line: &str) -> String {
    line.split_whitespace()
        .map(|t| {
            let color = match t.chars().next() {
                Some('<') => "white",
                Some('[') => "gray",
                _ => COMMAND,
            };
            format!("<{color}>{}</{color}>", escape_mini(t))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A help page in the look of the plugins' help (`pumbo_common::help`,
/// D-HELP-1): header, one line per entry (the command without the root, its
/// description in an aligned column, cut to the chat width), a click types
/// the command, hovering shows the full command, the details and the
/// permission, [`HELP_PER_PAGE`] per page with arrows. Only entries `allowed`
/// lets through. `page == 0`: every entry as plain lines (the console).
pub fn help_page(
    head: &HelpHeader<'_>,
    entries: &[HelpEntry],
    page: usize,
    allowed: impl Fn(&str) -> bool,
) -> Vec<Component> {
    let HelpHeader {
        title,
        version,
        section,
        root,
        help_command,
    } = *head;
    let visible: Vec<&HelpEntry> = entries
        .iter()
        .filter(|e| e.permission.is_none_or(&allowed))
        .collect();
    let full = |e: &HelpEntry| format!("{} {}", e.command, e.args).trim_end().to_string();
    if page == 0 {
        let width = visible.iter().map(|e| full(e).len()).max().unwrap_or(0) + 3;
        let mut out = vec![format!("{title} {version} · {section}   {root}")];
        out.extend(
            visible
                .iter()
                .map(|e| format!("  {:<width$}{}", full(e), e.summary)),
        );
        return out
            .iter()
            .map(|l| pumbo_text::parse_mini(&escape_mini(l)))
            .collect();
    }
    let pages = visible.len().div_ceil(HELP_PER_PAGE).max(1);
    let page = page.min(pages);
    let mut lines = vec![format!(
        "<{BRAND}><b>{}</b></{BRAND}><dark_gray> {} · </dark_gray><white>{}</white>   <click:suggest_command:'{root} '><{COMMAND}>{root}</{COMMAND}></click>",
        escape_mini(title),
        escape_mini(version),
        escape_mini(section)
    )];
    let shown: Vec<&HelpEntry> = visible
        .into_iter()
        .skip((page - 1) * HELP_PER_PAGE)
        .take(HELP_PER_PAGE)
        .collect();
    // Under the root the command is listed without it, like the plugins do.
    let listed = |e: &HelpEntry| {
        let all = full(e);
        all.strip_prefix(root)
            .and_then(|r| r.strip_prefix(' '))
            .filter(|r| !r.trim().is_empty())
            .map_or(all.clone(), str::to_string)
    };
    // The widest command up to COLUMN_MAX sets the description column.
    let column = shown
        .iter()
        .map(|e| text_width(&listed(e), false))
        .filter(|w| *w <= COLUMN_MAX)
        .max()
        .unwrap_or(0)
        + GAP;
    for e in shown {
        let all = full(e);
        let list = listed(e);
        let width = text_width(&list, false);
        let gap = if width + GAP <= column {
            column - width
        } else {
            GAP
        };
        let summary = cut(e.summary, CHAT_WIDTH.saturating_sub(width + gap));
        let suggest = if e.args.is_empty() {
            e.command.to_string()
        } else {
            format!("{} ", e.command)
        };
        let details = if e.details.is_empty() {
            String::new()
        } else {
            format!(
                "<newline><gray>{}</gray>",
                escape_mini(e.details).replace('\n', "<newline>")
            )
        };
        let permission = e.permission.map_or(String::new(), |p| {
            format!(
                "<newline><dark_gray>Permission: {}</dark_gray>",
                escape_mini(p)
            )
        });
        let tooltip = format!(
            "{}<newline><white>{}</white>{details}<newline>{permission}<newline><dark_gray><i>Click to type it in chat",
            syntax(&all),
            escape_mini(e.summary)
        )
        .replace('\'', "\\'");
        lines.push(format!(
            "<click:suggest_command:'{suggest}'><hover:show_text:'{tooltip}'>{}{}<gray>{}</gray></hover></click>",
            syntax(&list),
            pad(gap),
            escape_mini(&summary)
        ));
    }
    let arrow = |symbol: &str, target: Option<usize>, hover: &str| match target {
        Some(n) => format!(
            "<click:run_command:'{help_command} {n}'><hover:show_text:'<gray>{hover}'><{BRAND}><b>{symbol}</b></{BRAND}></hover></click>"
        ),
        None => format!("<dark_gray>{symbol}</dark_gray>"),
    };
    let hint = "<dark_gray>Hover a command for details, click to type it.";
    lines.push(if pages > 1 {
        format!(
            "{} <gray>{page}/{pages}</gray> {}   {hint}",
            arrow("◀", (page > 1).then(|| page - 1), "Previous page"),
            arrow("▶", (page < pages).then_some(page + 1), "Next page"),
        )
    } else {
        hint.to_string()
    });
    lines.iter().map(|l| pumbo_text::parse_mini(l)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn e(command: &'static str, args: &'static str, node: Option<&'static str>) -> HelpEntry {
        HelpEntry {
            command,
            args,
            summary: "Does it",
            details: "",
            permission: node,
        }
    }

    const ENTRIES: &[HelpEntry] = &[
        e("/server", "[name]", Some("p.server")),
        HelpEntry {
            command: "/find",
            args: "<player>",
            summary: "Shows a player's server",
            details: "Example: /find Steve",
            permission: Some("p.find"),
        },
        e("/send", "<player|all> <server>", Some("p.send")),
        e("/prox version", "", None),
        e("/prox a", "", Some("p.a")),
        e("/prox b", "", Some("p.b")),
        e("/prox c", "", Some("p.c")),
        e("/prox d", "", Some("p.d")),
        e("/prox e", "", Some("p.e")),
        e("/prox f", "", Some("p.f")),
    ];

    const HEAD: HelpHeader<'static> = HelpHeader {
        title: "PumboProx",
        version: "1.2.3",
        section: "Proxy",
        root: "/prox",
        help_command: "/prox help",
    };

    #[test]
    fn help_header_permissions_and_pages() {
        let all = help_page(&HEAD, ENTRIES, 1, |_| true);
        assert_eq!(all[0].plain_text(), "PumboProx 1.2.3 · Proxy   /prox");
        assert_eq!(all.len(), 1 + HELP_PER_PAGE + 1);
        let words = |c: &Component| {
            c.plain_text()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(words(&all[1]), "/server [name] Does it");
        // A quote in a description does not break the tooltip.
        assert_eq!(words(&all[2]), "/find <player> Shows a player's server");
        assert!(format!("{:?}", all[2]).contains("Example: /find Steve"));
        // Under the root the command is listed without it; a click types it.
        assert_eq!(words(&all[4]), "version Does it");
        let send = format!("{:?}", all[3]);
        assert!(send.contains("SuggestCommand(\"/send \")") && send.contains("p.send"));
        let footer = all.last().unwrap();
        assert!(footer.plain_text().starts_with("◀ 1/2 ▶"));
        assert!(format!("{footer:?}").contains("RunCommand(\"/prox help 2\")"));
        let second = help_page(&HEAD, ENTRIES, 9, |_| true);
        assert_eq!(second.len(), 1 + 2 + 1);
        assert!(second.last().unwrap().plain_text().starts_with("◀ 2/2 ▶"));

        // Only what the sender may use; one page, no arrows.
        let guest = help_page(&HEAD, ENTRIES, 1, |n| n == "p.server");
        let text: Vec<String> = guest.iter().map(Component::plain_text).collect();
        assert_eq!(text.len(), 4, "{text:?}");
        assert!(text[1].starts_with("/server") && text[2].starts_with("version"));
        assert!(!text[3].contains('▶'));

        // The console: every entry, plain, no pages.
        let console = help_page(&HEAD, ENTRIES, 0, |_| true);
        assert_eq!(console.len(), 1 + ENTRIES.len());
        assert!(
            console[3]
                .plain_text()
                .starts_with("  /send <player|all> <server>   Does it")
        );
    }
}

#[cfg(test)]
mod width_tests {
    use super::*;

    #[test]
    fn long_lines_are_cut_to_the_chat_width() {
        const LONG: &[HelpEntry] = &[HelpEntry {
            command: "/prox server new",
            args: "<name> [#n|tag|latest] [template]",
            summary: "Creates a server from a template with the chosen version of the server software",
            details: "",
            permission: None,
        }];
        let head = HelpHeader {
            title: "PumboProx",
            version: "1",
            section: "Servers",
            root: "/prox server",
            help_command: "/prox server help",
        };
        let page = help_page(&head, LONG, 1, |_| true);
        let line = page[1].plain_text();
        assert!(
            line.starts_with("new <name>") && line.ends_with("..."),
            "{line}"
        );
        // Bold padding spaces are 5 px.
        assert!(text_width(&line, false) <= CHAT_WIDTH + 4, "{line}");
        assert_eq!(cut("abc", 100), "abc");
        assert_eq!(pad(12), "   ");
        assert_eq!(pad(13), "  <b> </b>");
        // Widths below 12 px round down to the nearest exact one.
        assert_eq!(pad(11), "<b>  </b>");
        // `ł` is 4 px, as in every other column of chat.
        assert_eq!(cut("łłłłłł", 20), "łłł...");
    }
}
