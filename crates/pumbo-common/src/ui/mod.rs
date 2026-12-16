//! The chat look of the Pumbo plugins: the layout of PumboPerms, in the palette
//! of each plugin.
//!
//! Every plugin has a [`Palette`] of four colours and a tag of two letters in
//! them (`[PA]`, `[PB]`, `[UI]`); PumboPerms keeps its own (`[PP]`, grey
//! brackets, orange "P"). [`Ui`] holds them and draws what every plugin shows
//! in chat: a ruled bar with the tag in front ([`Ui::bar`]). Words come from
//! the plugin's message files; colours, the tag, the bars and the columns come
//! from here, so a translation never repeats colour codes.
//!
//! A plugin writes three kinds of text:
//!
//! - a **panel** (help, a list, a card, stats): a bar with the title on top,
//!   rows, a bar at the bottom (with page arrows when there are pages), the
//!   tag in front of every line, as in PumboPerms ([`Ui::panel`]);
//! - a **message to a player** as a player (logging in, a check, "you are
//!   muted"): no tag, an indent and a dot `•` in the light colour, so the text
//!   starts where it starts after a tag ([`Ui::player`]);
//! - an **admin reply** (an answer to a command, a staff notification, an
//!   error, a usage line): one line looks like a message to a player, a reply
//!   of several lines becomes a panel ([`Ui::admin`]).
//!
//! The look follows the kind of text, never whom it is about: one line has a
//! dot in front and the colour of its tone, and the tag starts every line of a
//! panel. The `prefix` message of the plugin is empty by default; a
//! server that writes its own stands it in place of the indent and the dot.
//!
//! The console gets the text without the tag, bars and colours
//! ([`Ui::console`]).

mod colors;
mod rows;

pub use colors::Colors;
pub use rows::{Column, column, dot, filled, meter, step, strip};

use crate::lang::Lang;
use crate::rich::{self, CHAT_WIDTH, Click, Line, Segment, Text};
use crate::style::{self, BRAND, LABEL, MUTED, VALUE};
use crate::text::{Color, Style};

/// The dot in front of a line and the space after it (3 + 4 px).
const DOT: &str = "• ";

/// The colours of one plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Palette {
    /// The brackets of the tag: a dark shade of the plugin's colour, which
    /// stays back like the grey brackets of `[PP]`.
    pub brackets: Color,
    /// The first letter of the tag, the left half of a bar, active page
    /// arrows and the filled part of a meter.
    pub dark: Color,
    /// The second letter of the tag, the name of the plugin after "Pumbo",
    /// command words, titles of views, section headings and the right half
    /// of a bar.
    pub light: Color,
    /// Labels of fields (`Weight:`).
    pub labels: Color,
}

/// A plugin as it shows itself in chat: its name, the two letters of its tag
/// and its colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Plugin {
    /// `PumboAuth`: "Pumbo" in [`BRAND`] in the help, the rest in the light
    /// colour.
    pub name: &'static str,
    pub letters: [char; 2],
    pub palette: Palette,
}

/// PumboPerms, the model of the layout: `[PP]` in grey brackets with an
/// orange "P", a warm yellow.
pub const PERMS: Plugin = Plugin {
    name: "PumboPerms",
    letters: ['P', 'P'],
    palette: Palette { brackets: MUTED, dark: BRAND, light: style::accent::PERMS, labels: LABEL },
};
/// PumboAuth: blue.
pub const AUTH: Plugin = Plugin {
    name: "PumboAuth",
    letters: ['P', 'A'],
    palette: Palette {
        brackets: Color::Rgb(0x3663B3),
        dark: Color::Rgb(0x4D8DFF),
        light: Color::Rgb(0x7CC0FF),
        labels: Color::Rgb(0xA9B8FF),
    },
};
/// PumboBans: violet; the colour of a punishment says which one it is.
pub const BANS: Plugin = Plugin {
    name: "PumboBans",
    letters: ['P', 'B'],
    palette: Palette {
        brackets: Color::Rgb(0x7340B3),
        dark: Color::Rgb(0xA45CFF),
        light: Color::Rgb(0xC9A0FF),
        labels: Color::Rgb(0xF0B6F2),
    },
};
/// PumboFilter: sea green.
pub const FILTER: Plugin = Plugin {
    name: "PumboFilter",
    letters: ['P', 'F'],
    palette: Palette {
        brackets: Color::Rgb(0x0D8174),
        dark: Color::Rgb(0x12B8A6),
        light: Color::Rgb(0x4FE3C8),
        labels: Color::Rgb(0x9FE6D6),
    },
};
/// PumboProx: lime, apart from the green of success.
pub const PROX: Plugin = Plugin {
    name: "PumboProx",
    letters: ['P', 'X'],
    palette: Palette {
        brackets: Color::Rgb(0x5A8A16),
        dark: Color::Rgb(0x7FC21E),
        light: Color::Rgb(0xB9E84A),
        labels: Color::Rgb(0xDCF2A6),
    },
};
/// TabascoUI: red and flame; the letters of its short command `/ui`. Its
/// help shows the name in a flame through [`Ui::with_name`].
pub const TABASCO: Plugin = Plugin {
    name: "TabascoUI",
    letters: ['U', 'I'],
    palette: Palette {
        brackets: Color::Rgb(0xB3202A),
        dark: Color::Rgb(0xFF3B30),
        light: Color::Rgb(0xFF7A45),
        labels: Color::Rgb(0xFFB38A),
    },
};

/// The chat look of one plugin: its tag, colours and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ui {
    pub plugin: Plugin,
    pub palette: Palette,
    name: Option<Line>,
}

impl Ui {
    pub fn new(plugin: Plugin) -> Self {
        Self { plugin, palette: plugin.palette, name: None }
    }

    /// Other colours (the server's `colors` in the config).
    pub fn with_palette(mut self, palette: Palette) -> Self {
        self.palette = palette;
        self
    }

    /// The colours of the `colors:` section of the config over the plugin's own.
    pub fn with_colors(self, colors: &Colors) -> Self {
        let palette = colors.palette(self.plugin.palette);
        self.with_palette(palette)
    }

    /// The name in the top bar of the help as a line of its own (TabascoUI
    /// draws its name as a flame); without it "Pumbo" is orange and the rest
    /// of the name in the light colour.
    pub fn with_name(mut self, name: Line) -> Self {
        self.name = Some(name);
        self
    }

    /// The tag in front of the bars of a panel: the letters in bold, the dark
    /// one first, in brackets of their own shade
    /// (`&#3663b3[&#4d8dff&lP&#7cc0ff&lA&#3663b3] `).
    pub fn tag(&self) -> Line {
        let p = &self.palette;
        let [first, second] = self.plugin.letters;
        Line::from(Segment::colored("[", p.brackets))
            .with(Segment::new(first.to_string(), Style::colored(p.dark).bolded()))
            .with(Segment::new(second.to_string(), Style::colored(p.light).bolded()))
            .with(Segment::colored("] ", p.brackets))
    }

    /// The width of [`Ui::tag`] in pixels: 26, or 24 for `[UI]`.
    pub fn tag_width(&self) -> u32 {
        self.tag().width()
    }

    /// The start of a line of a panel between its bars: the tag, on every
    /// line as in PumboPerms, so the text stands in the column after it.
    pub fn indent(&self) -> Line {
        self.tag()
    }

    /// The chat width left after the tag (294 px after a tag of 26 px).
    pub fn room(&self) -> u32 {
        CHAT_WIDTH.saturating_sub(self.tag_width())
    }

    /// The name of the plugin in bold, for the top bar of the help.
    pub fn name(&self) -> Line {
        match &self.name {
            Some(line) => line.clone(),
            None => style::name(self.plugin.name, self.palette.light),
        }
    }

    /// The tag and a bar across the rest of the chat, `centre` in the middle:
    /// the left half in the dark colour, the right half in the light one.
    pub fn bar(&self, centre: Line) -> Line {
        self.tag().append(style::bar(centre, self.room(), self.palette.dark, self.palette.light))
    }

    /// A panel: the title in the top bar (a title wider than three quarters of
    /// the bar goes on a line of its own under a plain bar), the rows, the
    /// bottom bar with `foot` in its middle (page arrows from [`Ui::pages`], or
    /// nothing). Every line has the tag in front ([`Ui::indent`] between the
    /// bars).
    pub fn panel(&self, title: Line, rows: Vec<Line>, foot: Line) -> Text {
        let mut lines = Vec::with_capacity(rows.len() + 3);
        if title.width() * 4 <= self.room() * 3 {
            lines.push(self.bar(title));
        } else {
            lines.push(self.bar(Line::new()));
            lines.push(self.indent().append(title));
        }
        lines.extend(rows.into_iter().map(|row| self.indent().append(row)));
        lines.push(self.bar(foot));
        Text { lines }
    }

    /// The middle of a bottom bar with pages: `◀ 2/5 ▶`. An active arrow is in
    /// the dark colour and bold and runs `command <page>`; an inactive one is
    /// dark grey; the numbers are white.
    pub fn pages(&self, page: usize, pages: usize, command: &str) -> Line {
        let page = page.clamp(1, pages.max(1));
        let arrow = |symbol: &str, target: usize, active: bool| {
            if active {
                Segment::new(symbol, Style::colored(self.palette.dark).bolded())
                    .on_click(Click::Run(format!("{command} {target}")))
            } else {
                Segment::colored(symbol, MUTED)
            }
        };
        Line::from(arrow("◀", page.saturating_sub(1), page > 1))
            .with(Segment::new(" ", Style::default()))
            .with(Segment::colored(format!("{page}/{pages} "), VALUE))
            .with(arrow("▶", page + 1, page < pages))
    }

    /// An admin reply (made with [`style::message`] and the like, so in the
    /// colour of its tone). One line is a line like a message to a player
    /// ([`Ui::player`]): the indent and the dot, or the server's own `prefix`,
    /// in front. A text of several lines becomes a panel with its first line
    /// as the title (and its last line as the bottom bar when that is one
    /// already). A text that starts with a bar is a panel already: a line
    /// without the tag gets it, in place of spaces as wide as the tag where it
    /// has them. The plugin's `prefix` at the start of the text goes. Empty
    /// text (a disabled message) stays empty.
    pub fn admin(&self, lang: &Lang, text: Text) -> Text {
        let ruled = |l: &Line| l.segments.iter().any(|s| s.style.strikethrough);
        let mut lines = text.lines;
        let Some(first) = lines.first_mut() else { return Text::new() };
        *first = unprefixed(lang, std::mem::take(first));
        let (tag, pad) = (self.tag(), rich::pad(self.tag_width()));
        let tagged = |l: Line| if starts_with(&l, &tag) { l } else { tag.clone().append(l) };
        if lines.len() == 1 {
            let lead = self.lead(self.palette.light);
            let dressed = lines.first().is_some_and(|l| starts_with(l, &lead));
            return if dressed { Text { lines } } else { self.player(lang, Text { lines }) };
        }
        if lines.first().is_some_and(ruled) {
            let dressed = |l: Line| {
                if ruled(&l) {
                    tagged(l)
                } else if starts_with(&l, &tag) {
                    l
                } else {
                    // the tag in place of an indent of spaces as wide as it
                    tag.clone().append(without(l, &pad))
                }
            };
            return Text { lines: lines.into_iter().map(dressed).collect() };
        }
        let title = lines.remove(0);
        let bottom = if lines.last().is_some_and(ruled) { lines.pop() } else { None };
        let mut out = self.panel(title, lines, Line::new());
        if let Some(bar) = bottom {
            out.lines.pop();
            out.lines.push(tagged(bar));
        }
        out
    }

    /// A message to a player as a player: the indent and a dot in the light
    /// colour (26 px together, as wide as the tag), then the text. Lines after
    /// the first, and the rest of a line too long for the chat, start in the
    /// same column. The server's own `prefix` stands in place of the indent
    /// and the dot, and the lines after it stay as they are.
    pub fn player(&self, lang: &Lang, text: Text) -> Text {
        self.player_dot(lang, text, self.palette.light)
    }

    /// [`Ui::player`] with a dot in another colour (PumboBans: the colour of
    /// the punishment).
    pub fn player_dot(&self, lang: &Lang, text: Text, dot: Color) -> Text {
        let mut lines = text.lines.into_iter();
        let Some(first) = lines.next() else { return Text::new() };
        let first = unprefixed(lang, first);
        match self.own_prefix(lang) {
            Some(prefix) => Text { lines: std::iter::once(prefix.append(first)).chain(lines).collect() },
            None => self.hang(self.lead(dot), std::iter::once(first).chain(lines).collect()),
        }
    }

    /// `lines` cut at spaces to the room after the tag ([`Line::wrap`]): the
    /// first part after `first`, every other part after spaces as wide as the
    /// tag, so the text stays in one column.
    fn hang(&self, first: Line, lines: Vec<Line>) -> Text {
        let parts = lines.into_iter().flat_map(|line| line.wrap(self.room()));
        let lines = parts.enumerate().map(|(i, part)| {
            let lead = if i == 0 { first.clone() } else { rich::pad(self.tag_width()) };
            lead.append(part)
        });
        Text { lines: lines.collect() }
    }

    /// The indent and the dot in front of a line, as wide as the tag.
    pub fn lead(&self, dot: Color) -> Line {
        let dot = Segment::colored(DOT, dot);
        rich::pad(self.tag_width().saturating_sub(dot.width())).with(dot)
    }

    /// The server's own `prefix`, in place of the indent and the dot: `None`
    /// when it is empty or still the standard prefix of the older look
    /// (`PumboAuth » `), which an old message file keeps.
    pub fn own_prefix(&self, lang: &Lang) -> Option<Line> {
        let prefix = lang.get("prefix");
        let old = style::prefix_code(self.plugin.name, BRAND);
        (!prefix.trim().is_empty() && prefix != old).then(|| Line::parse(&prefix))
    }

    /// The text for the console: the plugin's `prefix` taken off, no tag or
    /// indent, no bars (a bar becomes its middle, a title or the page), no
    /// colours or actions.
    pub fn console(&self, lang: &Lang, text: Text) -> Text {
        let (tag, indent) = (self.tag().plain(), self.indent());
        let mut lines = Vec::with_capacity(text.lines.len());
        for (i, line) in text.lines.into_iter().enumerate() {
            let line = without(if i == 0 { unprefixed(lang, line) } else { line }, &indent);
            let plain = line.plain();
            let plain = plain.strip_prefix(tag.as_str()).unwrap_or(&plain);
            let ruled = line.segments.iter().any(|s| s.style.strikethrough);
            let plain = if ruled { plain.trim() } else { plain };
            if !(ruled && plain.is_empty()) {
                lines.push(Line::from(Segment::new(plain.to_string(), Style::default())));
            }
        }
        Text { lines }
    }
}

/// Whether `line` starts with the segments of `start` (text and style).
fn starts_with(line: &Line, start: &Line) -> bool {
    !start.is_empty()
        && line.segments.len() >= start.segments.len()
        && line.segments.iter().zip(&start.segments).all(|(a, b)| a.text == b.text && a.style == b.style)
}

/// `line` without the plugin's `prefix` at its start ([`style::message`]
/// puts it there).
fn unprefixed(lang: &Lang, line: Line) -> Line {
    without(line, &style::prefix(lang))
}

/// `line` without `start` at its start ([`starts_with`]).
fn without(line: Line, start: &Line) -> Line {
    if starts_with(&line, start) {
        Line { segments: line.segments.into_iter().skip(start.segments.len()).collect() }
    } else {
        line
    }
}

#[cfg(test)]
mod tests;
