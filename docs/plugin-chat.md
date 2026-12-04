[PumboProx](../README.md) · [Get started](getting-started.md) · [Configuration](configuration.md) · [Servers from the proxy](servers.md) · [Running it](running.md) · [Upgrading](upgrading.md) · [Commands](commands.md) · [PumboBridge](bridge.md) · [Bridge protocol](bridge-protocol.md) · [How it works](how-it-works.md) · [Writing plugins](writing-plugins.md) · [Plugin reference](plugins.md) · **Chat look**

---

# Chat look of plugins

The Pumbo plugins share one look in chat: the layout of PumboPerms, in the colours of each plugin. `pumbo_common::ui` draws it, so a plugin only supplies words (from its message files) and data. The examples below use PumboFilter.

## Three kinds of text

| | Panel | Admin reply | Message to a player |
| --- | --- | --- | --- |
| For | help, lists, cards, stats | answers to staff commands, staff notifications, errors, usage lines | what a player sees as a player: logging in, a check, "you are muted" |
| Looks like | a bar with the title, rows, a bar at the bottom | `   • Attack mode is now on.` | `   • Check passed.` |
| Tag `[PF]` | in front of the two bars; the lines between them start with spaces as wide as the tag | no: one line is a line like a message to a player | no: an indent and a dot in the plugin's colour, so the text starts in the same column as in a panel |
| Code | `Ui::panel` | `Ui::admin` | `Ui::player` |

The look follows the kind of text, never whom it is about: an answer about yourself and the same answer about another player look the same. A reply of several lines becomes a panel with its first line as the title. A line longer than the chat goes on under its own text, not under the tag or the dot (in a chat of the default width; a narrower chat and Bedrock clients wrap lines their own way). Tables (`Ui::table`) keep each column in one pixel in every row, and a long cell is cut with `...` so a row fits the chat (320 px). The console gets the same text without the tag, the bars and colours (`Ui::console`).

```rust
use pumbo_common::rich::Line;
use pumbo_common::style;
use pumbo_common::text::Args;
use pumbo_common::ui::{self, Ui};

let ui = Ui::new(ui::FILTER).with_colors(&cfg.colors);
// an admin reply: the dot and the sentence in the colour of its tone
let reply = ui.admin(&lang, style::success(&lang, "attack-set", &Args::new().arg(style::value("on"))));
// a panel with fields and a meter
let rows = vec![
    ui.field_value("Failed", "208"),
    ui.field("Passed", ui::meter(&[ui.palette.dark], 5_102, 5_310, 10)),
];
let stats = ui.panel(Line::parse("Stats"), rows, Line::new());
// a message to a player
let passed = ui.player(&lang, style::success(&lang, "check-passed", &Args::new()));
```

## Palettes

| Plugin | Tag | Brackets | Dark | Light | Labels |
| --- | --- | --- | --- | --- | --- |
| PumboPerms | `[PP]` | dark grey | `#F28C28` | `#FFD54F` | `#FFC27A` |
| PumboAuth | `[PA]` | `#3663B3` | `#4D8DFF` | `#7CC0FF` | `#A9B8FF` |
| PumboBans | `[PB]` | `#7340B3` | `#A45CFF` | `#C9A0FF` | `#F0B6F2` |
| PumboFilter | `[PF]` | `#0D8174` | `#12B8A6` | `#4FE3C8` | `#9FE6D6` |
| PumboProx | `[PX]` | `#5A8A16` | `#7FC21E` | `#B9E84A` | `#DCF2A6` |
| TabascoUI | `[UI]` | `#B3202A` | `#FF3B30` | `#FF7A45` | `#FFB38A` |

The dark colour is the first letter of the tag, the left half of a bar, active page arrows and meters. The light one is the second letter, the name after "Pumbo", command words, titles, the dot in front of a line and the right half of a bar. "Pumbo" in a name stays orange. Green, red, yellow and grey stay the tones of success, errors, warnings and information; values are white.

## What a server can change

| Option | Where | What it does |
| --- | --- | --- |
| `prefix` | the plugin's message file | Stands in place of the indent and the dot in front of a line: a message to a player or an admin reply of one line. Empty by default. The standard prefix of older versions (`PumboFilter » `) counts as empty, so an old file does not bring the old look back. The bars of panels always have the tag. |
| `colors` | the plugin's `config.yml` | The four colours as `#rrggbb`: `brackets`, `dark`, `light`, `labels`. An empty value keeps the built-in colour; a wrong one gives a warning naming the option. `reload` reads them again. |
| `commands.aliases` | the plugin's `config.yml` | Short commands (`[pf]`). The first one is the command the help shows; without aliases the help shows the full name, which always works. |

A message file the server changed keeps every change when the plugin updates: a line that still has the previous built-in text gets the new one, new texts are added at the end, and a text the plugin no longer has goes when nobody changed it. The file before is kept in `.generated/` next to it.
