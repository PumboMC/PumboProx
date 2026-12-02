//! Command help shared by every Pumbo plugin.
//!
//! A [`Help`] holds the entries of one plugin or one part of it (players,
//! admins) and renders them in two ways:
//!
//! - [`Help::chat`]: one page of at most [`PER_PAGE`] entries. A header with the
//!   plugin name and version, the section, the root command and its short
//!   alias (`PumboAuth 0.1.0 · Admin   /pumboauth /pa`), then one command per line with its short description in an
//!   aligned column, then `◀ 1/3 ▶` (the arrows run the previous or next page)
//!   and a short hint. Commands under the root are listed without it, which
//!   leaves room for the descriptions. A click on an entry types the full
//!   command into the chat box; hovering shows the full command, the whole
//!   description, the example, and the permission it needs. Lines are cut to
//!   the chat width ([`crate::rich::CHAT_WIDTH`]); the tooltip has everything.
//! - [`Help::console`]: every entry, no pages, no colours, aligned by
//!   characters.
//!
//! Both list only what the sender may use. Other technical lines belong to the
//! `version` subcommand ([`crate::style::version`]).
//!
//! [`Help::palette`] draws the help in the colours of a plugin ([`crate::ui`]):
//! the dark colour on the left half of the bars and on active arrows, the
//! light one for command words, the tag on the bars only. Entries can then
//! carry the name of their page ([`Entry::page`]: a page per section, its name
//! in the bottom bar), their own colour, a shorter text for the line than the
//! tooltip shows and their own click.

use crate::command::Commands;
use crate::lang::Lang;
use crate::rich::{self, CHAT_WIDTH, Click, Line, Segment, Text};
use crate::style::{self, BRAND, INFO, MUTED, VALUE};
use crate::text::{self, Args, Color, Style};
use crate::ui::Palette;

/// Entries on one chat page.
pub const PER_PAGE: usize = 8;

/// Space between a command and its description in chat, in pixels.
const GAP: u32 = 12;

/// Commands wider than this (in pixels) never set the description column;
/// their description follows after [`GAP`]. See [`column`].
const COLUMN_MAX: u32 = 180;

/// Space between a command and its description in the console, in characters.
const CONSOLE_GAP: usize = 3;

/// One command in the help.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// The command as typed, without arguments: `/pumbobans ban`.
    pub command: String,
    /// Arguments: `<required>`, `[optional]`, other words typed as they are.
    pub args: String,
    /// Short description for the help line, a few words (the line is cut to the
    /// chat width). `&` codes allowed.
    pub summary: String,
    /// Longer description or example, shown when hovering; `\n` starts a new
    /// line. Empty: none.
    pub details: String,
    /// Permission the sender needs; `None`: everyone.
    pub permission: Option<String>,
    /// What the chat line shows instead of the command and its arguments
    /// (`ban <player> [time] [reason]` for `/ban` with its flags); the tooltip
    /// keeps the whole syntax. Empty: the command as usual.
    pub label: String,
    /// The colour of the command words in the line and the tooltip; `None`:
    /// the plugin's.
    pub color: Option<Color>,
    /// What a click types; `None`: [`Entry::suggestion`].
    pub click: Option<String>,
    /// The page of the entry, by its name (`Punish`); with named pages the
    /// help has one page per name, in the order of the entries.
    pub page: String,
}

impl Entry {
    pub fn new(command: impl Into<String>, summary: impl Into<String>) -> Self {
        Self { command: command.into(), summary: summary.into(), ..Self::default() }
    }

    pub fn args(mut self, args: impl Into<String>) -> Self {
        self.args = args.into();
        self
    }

    pub fn details(mut self, details: impl Into<String>) -> Self {
        self.details = details.into();
        self
    }

    pub fn permission(mut self, permission: impl Into<String>) -> Self {
        self.permission = Some(permission.into());
        self
    }

    /// The text of the chat line ([`Entry::label`]).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// The colour of the command words ([`Entry::color`]).
    pub fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// What a click types ([`Entry::click`]).
    pub fn click(mut self, click: impl Into<String>) -> Self {
        self.click = Some(click.into());
        self
    }

    /// The page of the entry ([`Entry::page`]).
    pub fn page(mut self, page: impl Into<String>) -> Self {
        self.page = page.into();
        self
    }

    /// The command with its arguments.
    pub fn syntax(&self) -> String {
        if self.args.is_empty() { self.command.clone() } else { format!("{} {}", self.command, self.args) }
    }

    /// What a click types into the chat box: the command, with a space when it
    /// takes arguments.
    pub fn suggestion(&self) -> String {
        if self.args.is_empty() { self.command.clone() } else { format!("{} ", self.command) }
    }

    fn allowed(&self, allowed: &impl Fn(&str) -> bool) -> bool {
        self.permission.as_deref().is_none_or(allowed)
    }
}

/// The help of one plugin or one section of it.
#[derive(Debug, Clone)]
pub struct Help {
    plugin: String,
    accent: Color,
    version: String,
    alias: String,
    section: String,
    help_command: String,
    root: String,
    per_page: usize,
    entries: Vec<Entry>,
    tag: Line,
    marker: Line,
    whole: bool,
    framed: bool,
    palette: Option<Palette>,
    name: Option<Line>,
    permission_name: Option<fn(&str) -> String>,
}

impl Help {
    /// `plugin` is the name in the header (`PumboAuth`), `accent` its colour
    /// ([`style::accent`]), `help_command` the command that shows this help
    /// (`/pumboauth help`); page arrows run it with the page number.
    pub fn new(plugin: impl Into<String>, accent: Color, help_command: impl Into<String>) -> Self {
        Self {
            plugin: plugin.into(),
            accent,
            version: String::new(),
            alias: String::new(),
            section: String::new(),
            help_command: help_command.into(),
            root: String::new(),
            per_page: PER_PAGE,
            entries: Vec::new(),
            tag: Line::new(),
            marker: Line::new(),
            whole: false,
            framed: false,
            palette: None,
            name: None,
            permission_name: None,
        }
    }

    /// The help of a command tree: one entry per subcommand, with the
    /// description and details messages of each and its permission; the root is
    /// [`Commands::root`].
    pub fn from_commands<H>(plugin: impl Into<String>, accent: Color, commands: &Commands<H>, lang: &Lang) -> Self {
        let root = commands.root();
        let mut help = Self::new(plugin, accent, commands.help_line()).root(root.clone());
        if let Some(a) = commands.alias_of_root() {
            help = help.alias(a);
        }
        for sub in commands.subs() {
            help.push(
                Entry::new(format!("{root} {}", sub.name), message(lang, sub.description))
                    .args(sub.usage)
                    .details(message(lang, sub.details))
                    .permission(commands.permission(sub)),
            );
        }
        help
    }

    /// Version after the plugin name in the header.
    pub fn version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    /// A shorter command for the root (`/pa` for `/pumboauth`), after it in
    /// the header.
    pub fn alias(mut self, alias: impl Into<String>) -> Self {
        self.alias = alias.into();
        self
    }

    /// Section shown after the plugin name (`Admin`); already translated.
    pub fn section(mut self, section: impl Into<String>) -> Self {
        self.section = section.into();
        self
    }

    /// The command the entries are subcommands of (`/pumboauth`). Chat lists
    /// them without it and shows it once in the header; clicks, tooltips and the
    /// console use the full command. Entries outside it (`/login`) stay whole.
    pub fn root(mut self, root: impl Into<String>) -> Self {
        self.root = root.into();
        self
    }

    /// Entries on one chat page (at least 1).
    pub fn per_page(mut self, n: usize) -> Self {
        self.per_page = n.max(1);
        self
    }

    /// A tag in front of every chat line and a marker in front of each
    /// command line after it (PumboPerms: `[PP] > user <player>`); with a
    /// [`Help::palette`] the tag stands on the bars only and the lines between
    /// them start with spaces as wide as it. The description column and the
    /// cut to the chat width count both.
    pub fn tag(mut self, tag: Line, marker: Line) -> Self {
        self.tag = tag;
        self.marker = marker;
        self
    }

    /// A description in the chat line only when it fits whole; the tooltip
    /// always has it. Without this, a long description is cut with `...`.
    pub fn whole_descriptions(mut self) -> Self {
        self.whole = true;
        self
    }

    /// A ruled bar on top with the name, version and root in the middle, and
    /// one at the bottom with the page arrows ([`style::bar`]); the hint moves
    /// into the tooltip of the name.
    pub fn framed(mut self) -> Self {
        self.framed = true;
        self
    }

    /// The colours of a plugin ([`crate::ui::Palette`]): bars from the dark
    /// to the light colour, active arrows in the dark one, command words in
    /// the light one, the bottom bar with the page as in the views
    /// (`Punish  ◀ 1/2 ▶`), and the tag on the bars only, as in a panel
    /// ([`crate::ui::Ui::panel`]).
    pub fn palette(mut self, palette: Palette) -> Self {
        self.accent = palette.light;
        self.palette = Some(palette);
        self
    }

    /// The name in the top bar as a line of its own (TabascoUI's flame);
    /// without it "Pumbo" is orange and the rest of the name in the colour of
    /// the command words.
    pub fn name(mut self, name: Line) -> Self {
        self.name = Some(name);
        self
    }

    /// How the tooltip writes a permission: the platform's form
    /// (`pumboauth:reload` on Pumpkin for `pumbo.auth.reload`).
    pub fn permission_names(mut self, name: fn(&str) -> String) -> Self {
        self.permission_name = Some(name);
        self
    }

    /// Adds an entry (builder style).
    pub fn entry(mut self, entry: Entry) -> Self {
        self.entries.push(entry);
        self
    }

    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Entries the sender may use, in the order they were added.
    pub fn visible(&self, allowed: impl Fn(&str) -> bool) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.allowed(&allowed)).collect()
    }

    /// Number of chat pages for the sender (at least 1).
    pub fn page_count(&self, allowed: impl Fn(&str) -> bool) -> usize {
        self.pages(self.visible(allowed)).len()
    }

    /// The entries of every chat page: one page per name of [`Entry::page`]
    /// when the entries have names, else [`Help::per_page`] entries a page.
    fn pages<'a>(&self, visible: Vec<&'a Entry>) -> Vec<Vec<&'a Entry>> {
        let mut pages: Vec<Vec<&'a Entry>> = Vec::new();
        if visible.iter().any(|e| !e.page.is_empty()) {
            for entry in visible {
                match pages.last_mut() {
                    Some(page) if page.last().is_some_and(|last| last.page == entry.page) => page.push(entry),
                    _ => pages.push(vec![entry]),
                }
            }
        } else {
            pages = visible.chunks(self.per_page).map(<[&Entry]>::to_vec).collect();
        }
        if pages.is_empty() {
            pages.push(Vec::new());
        }
        pages
    }

    /// Page `page` (counted from 1, out of range: the nearest page) for a
    /// player.
    pub fn chat(&self, lang: &Lang, page: usize, allowed: impl Fn(&str) -> bool) -> Text {
        let visible = self.visible(allowed);
        let mut all = self.pages(visible.clone());
        let pages = all.len();
        let page = page.clamp(1, pages);
        let room = CHAT_WIDTH.saturating_sub(self.tag.width());
        let head = if self.framed { self.bar(self.bar_title(lang), room) } else { self.header(lang).truncate(room) };
        let mut out = Text::from(self.tag.clone().append(head));
        if visible.is_empty() {
            for line in Text::parse_with(&lang.get("command-help-empty"), Style::colored(INFO)).lines {
                out.push(self.start().append(line));
            }
            if self.palette.is_some() {
                out.push(self.tag.clone().append(self.bar(Line::new(), self.room())));
            }
            return out;
        }
        let shown: Vec<&Entry> = all.get_mut(page - 1).map(std::mem::take).unwrap_or_default();
        let section = shown.first().map(|e| e.page.clone()).unwrap_or_default();
        let rows: Vec<(Line, Line)> = shown
            .iter()
            .map(|e| {
                let listed = if e.label.is_empty() { self.listed(e) } else { e.label.clone() };
                (
                    style::syntax(&listed, e.color.unwrap_or(self.accent)),
                    Line::parse_with(&e.summary, Style::colored(INFO)),
                )
            })
            .collect();
        let lead = self.start().append(self.marker.clone());
        let room = CHAT_WIDTH.saturating_sub(lead.width());
        let column = column(&rows.iter().map(|(c, d)| (c.width(), d.width())).collect::<Vec<_>>(), room);
        for (entry, (listed, summary)) in shown.into_iter().zip(rows) {
            let line =
                chat_entry(lang, self.accent, entry, listed, summary, column, room, self.whole, self.permission_name);
            out.push(lead.clone().append(line));
        }
        if self.palette.is_some() {
            out.push(self.tag.clone().append(self.bar(self.pager(lang, &section, page, pages), self.room())));
            return out;
        }
        if let Some(footer) = self.footer(lang, page, pages) {
            out.push(footer);
        }
        out
    }

    /// Every entry for the console: no pages, no colours.
    pub fn console(&self, lang: &Lang, allowed: impl Fn(&str) -> bool) -> Text {
        let visible = self.visible(allowed);
        let mut out = Text::from(Line::from(Segment::new(self.title(), Style::default())));
        if visible.is_empty() {
            out.push(Line::from(Segment::new(text::strip(&lang.get("command-help-empty")), Style::default())));
            return out;
        }
        let width = visible.iter().map(|e| e.syntax().chars().count()).max().unwrap_or(0) + CONSOLE_GAP;
        for entry in visible {
            let summary = text::strip(&entry.summary);
            let line = if summary.is_empty() {
                format!("  {}", entry.syntax())
            } else {
                format!("  {:<width$}{summary}", entry.syntax())
            };
            out.push(Line::from(Segment::new(line, Style::default())));
        }
        out
    }

    fn title(&self) -> String {
        let name =
            if self.version.is_empty() { self.plugin.clone() } else { format!("{} {}", self.plugin, self.version) };
        let title = if self.section.is_empty() { name } else { format!("{name} · {}", self.section) };
        let commands: Vec<&str> =
            [&self.root, &self.alias].into_iter().map(String::as_str).filter(|c| !c.is_empty()).collect();
        if commands.is_empty() { title } else { format!("{title}   {}", commands.join(" ")) }
    }

    fn header(&self, lang: &Lang) -> Line {
        let mut line = style::name(&self.plugin, self.accent);
        if !self.version.is_empty() {
            line = line.with(Segment::colored(format!(" {}", self.version), MUTED));
        }
        if !self.section.is_empty() {
            line = line.with(Segment::colored(" · ", MUTED)).with(Segment::colored(self.section.as_str(), VALUE));
        }
        if !self.root.is_empty() {
            let mut root = Segment::colored(self.root.as_str(), style::words(self.accent))
                .on_click(Click::Suggest(format!("{} ", self.root)));
            let hover = lang.get("command-help-click");
            if !hover.is_empty() {
                root = root.on_hover(Text::parse_with(&hover, Style::colored(INFO)));
            }
            line = line.with(Segment::new("   ", Style::default())).with(root);
            if !self.alias.is_empty() {
                let alias =
                    Segment::colored(self.alias.as_str(), INFO).on_click(Click::Suggest(format!("{} ", self.alias)));
                line = line.with(Segment::new(" ", Style::default())).with(alias);
            }
        }
        line
    }

    /// The command and arguments of an entry as chat lists them: without the
    /// root when the command is under it.
    fn listed(&self, entry: &Entry) -> String {
        let full = entry.syntax();
        if self.root.is_empty() {
            return full;
        }
        match full.strip_prefix(self.root.as_str()).and_then(|rest| rest.strip_prefix(' ')) {
            Some(rest) if !rest.trim().is_empty() => rest.to_string(),
            _ => full,
        }
    }

    /// The middle of the top bar: the name with the hint as its tooltip, the
    /// version and the root.
    fn bar_title(&self, lang: &Lang) -> Line {
        let mut line = self.name.clone().unwrap_or_else(|| style::name(&self.plugin, self.accent));
        let hint = lang.get("command-help-hint");
        if !hint.is_empty() {
            line = line.on_hover(Text::parse_with(&hint, Style::colored(INFO)));
        }
        if !self.version.is_empty() {
            line = line.with(Segment::colored(format!(" {}", self.version), MUTED));
        }
        if !self.root.is_empty() {
            let mut root = Segment::colored(self.root.as_str(), style::words(self.accent))
                .on_click(Click::Suggest(format!("{} ", self.root)));
            let hover = lang.get("command-help-click");
            if !hover.is_empty() {
                root = root.on_hover(Text::parse_with(&hover, Style::colored(INFO)));
            }
            line = line.with(Segment::colored(" · ", MUTED)).with(root);
        }
        line
    }

    /// A bar across `room` in the brand colour and the colour of the command
    /// words.
    fn bar(&self, centre: Line, room: u32) -> Line {
        match self.palette {
            Some(p) => style::bar(centre, room, p.dark, p.light),
            None => style::bar(centre, room, BRAND, style::words(self.accent)),
        }
    }

    /// The start of a line between the bars: with a palette spaces as wide
    /// as the tag, else the tag (PumboPerms keeps it on every line).
    fn start(&self) -> Line {
        if self.palette.is_some() { rich::pad(self.tag.width()) } else { self.tag.clone() }
    }

    /// The chat width after the tag.
    fn room(&self) -> u32 {
        CHAT_WIDTH.saturating_sub(self.tag.width())
    }

    /// The middle of the bottom bar with a palette: the name of the page and
    /// the arrows when there are pages (`Punish  ◀ 1/2 ▶`).
    fn pager(&self, lang: &Lang, section: &str, page: usize, pages: usize) -> Line {
        let mut line = Line::new();
        if pages < 2 {
            return line;
        }
        if !section.is_empty() {
            line.push(Segment::colored(section, self.accent));
            line.push(Segment::new("  ", Style::default()));
        }
        line.push(self.arrow("◀", page > 1, page.saturating_sub(1), lang.get("command-help-previous")));
        line.push(Segment::new(" ", Style::default()));
        line.push(Segment::colored(format!("{page}/{pages} "), VALUE));
        line.push(self.arrow("▶", page < pages, page + 1, lang.get("command-help-next")));
        line
    }

    fn footer(&self, lang: &Lang, page: usize, pages: usize) -> Option<Line> {
        let mut line = Line::new();
        if pages > 1 {
            line.push(self.arrow("◀", page > 1, page.saturating_sub(1), lang.get("command-help-previous")));
            line.push(Segment::colored(format!(" {page}/{pages} "), INFO));
            line.push(self.arrow("▶", page < pages, page + 1, lang.get("command-help-next")));
        }
        if self.framed {
            return Some(self.tag.clone().append(self.bar(line, CHAT_WIDTH.saturating_sub(self.tag.width()))));
        }
        let hint = lang.get("command-help-hint");
        if !hint.is_empty() {
            if !line.is_empty() {
                line.push(Segment::new("   ", Style::default()));
            }
            line = line.append(Line::parse_with(&hint, Style::colored(MUTED)));
        }
        (!line.is_empty()).then(|| self.tag.clone().append(line.truncate(CHAT_WIDTH.saturating_sub(self.tag.width()))))
    }

    fn arrow(&self, symbol: &str, enabled: bool, target: usize, hover: String) -> Segment {
        if !enabled {
            return Segment::colored(symbol, MUTED);
        }
        let color = self.palette.map_or(BRAND, |p| p.dark);
        let segment = Segment::new(symbol, Style::colored(color).bolded())
            .on_click(Click::Run(format!("{} {target}", self.help_command)));
        if hover.is_empty() { segment } else { segment.on_hover(Text::parse_with(&hover, Style::colored(INFO))) }
    }
}

fn message(lang: &Lang, key: &str) -> String {
    if key.is_empty() { String::new() } else { lang.get(key) }
}

/// The description column in pixels for rows of (command width, description
/// width): the widest command (up to [`COLUMN_MAX`]) plus [`GAP`] at which no
/// aligned description has to be cut; when every choice cuts one, the
/// narrowest. Commands wider than the column get their description after
/// [`GAP`] instead. `room`: the chat width left after the tag and marker.
fn column(rows: &[(u32, u32)], room: u32) -> u32 {
    let mut candidates: Vec<u32> = rows.iter().map(|(w, _)| w + GAP).filter(|c| *c <= COLUMN_MAX + GAP).collect();
    candidates.sort_unstable_by(|a, b| b.cmp(a));
    candidates.dedup();
    let fits = |c: u32| rows.iter().filter(|(w, _)| w + GAP <= c).all(|(_, d)| c + d <= room);
    candidates.iter().copied().find(|c| fits(*c)).or_else(|| candidates.last().copied()).unwrap_or(COLUMN_MAX + GAP)
}

/// One help line: the listed command, padding up to the column, the
/// description; cut to `room` (the chat width left after the tag and
/// marker). With `whole`, a description that does not fit is left out instead.
/// Clicking types the full command.
#[allow(clippy::too_many_arguments)]
fn chat_entry(
    lang: &Lang,
    accent: Color,
    entry: &Entry,
    listed: Line,
    summary: Line,
    column: u32,
    room: u32,
    whole: bool,
    permission_name: Option<fn(&str) -> String>,
) -> Line {
    let width = listed.width();
    let mut line = listed;
    if !summary.is_empty() {
        let pad = if width + GAP <= column { column - width } else { GAP };
        if !whole || width + pad + summary.width() <= room {
            line = line.append(rich::pad(pad)).append(summary);
        }
    }
    let click = entry.click.clone().unwrap_or_else(|| entry.suggestion());
    line.truncate(room).on_click(Click::Suggest(click)).on_hover(tooltip(lang, accent, entry, permission_name))
}

/// The tooltip of an entry: the full command, the whole description, the
/// details, then the permission and what a click does.
fn tooltip(lang: &Lang, accent: Color, entry: &Entry, permission_name: Option<fn(&str) -> String>) -> Text {
    let mut text = Text::from(style::syntax(&entry.syntax(), entry.color.unwrap_or(accent)));
    text.extend(Text::parse_with(&entry.summary, Style::colored(VALUE)));
    text.extend(Text::parse_with(&entry.details, Style::colored(INFO)));
    let mut meta = Text::new();
    if let Some(permission) = &entry.permission {
        let shown = permission_name.map_or_else(|| permission.clone(), |name| name(permission));
        let line = lang.format("command-help-permission", &Args::new().arg(text::escape(&shown)));
        meta.extend(Text::parse_with(&line, Style::colored(MUTED)));
    }
    meta.extend(Text::parse_with(&lang.get("command-help-click"), Style::colored(MUTED).italicized()));
    if !meta.is_empty() {
        text.push(Line::new());
        text.extend(meta);
    }
    text
}

#[cfg(test)]
mod palette;

#[cfg(test)]
mod tests;
