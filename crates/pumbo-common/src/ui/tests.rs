use super::*;
use crate::rich::Line;
use crate::text::Style;

/// A line as runs of (text, style): neighbouring segments in one style are
/// one run, empty ones are dropped, so `&8a&8b` and `&8ab` compare equal.
pub(super) fn runs(line: &Line) -> Vec<(String, Style)> {
    let mut out: Vec<(String, Style)> = Vec::new();
    for s in line.segments.iter().filter(|s| !s.text.is_empty()) {
        match out.last_mut() {
            Some((text, style)) if *style == s.style => text.push_str(&s.text),
            _ => out.push((s.text.clone(), s.style)),
        }
    }
    out
}

/// `expected` (`&` codes, as in the mockups) and `line` show the same runs.
#[track_caller]
pub(super) fn same(line: &Line, expected: &str) {
    assert_eq!(runs(line), runs(&Line::parse(expected)), "\n got: {}\nwant: {expected}", line.legacy());
}

/// The top bar of the help as the help draws it: name, version, root.
fn help_bar(ui: &Ui, version: &str, root: &str) -> Line {
    let centre = ui
        .name()
        .with(Segment::colored(format!(" {version}"), MUTED))
        .with(Segment::colored(" · ", MUTED))
        .with(Segment::colored(root, ui.palette.light));
    ui.bar(centre)
}

/// Screen S1 of the chat UI mockups: the tag and the top bar of the help of
/// every plugin.
#[test]
fn tags_and_bars_of_every_plugin() {
    let cases = [
        (
            AUTH,
            "0.1.3-beta",
            "/pa",
            "&#3663b3[&#4d8dff&lP&#7cc0ff&lA&#3663b3] &#4d8dff&m                 &r &#f28c28&lPumbo&#7cc0ff&lAuth&8 0.1.3-beta&8 · &#7cc0ff/pa&r &#7cc0ff&m                 ",
        ),
        (
            BANS,
            "0.1.3-beta",
            "/pb",
            "&#7340b3[&#a45cff&lP&#c9a0ff&lB&#7340b3] &#a45cff&m                 &r &#f28c28&lPumbo&#c9a0ff&lBans&8 0.1.3-beta&8 · &#c9a0ff/pb&r &#c9a0ff&m                 ",
        ),
        (
            FILTER,
            "0.1.3-beta",
            "/pf",
            "&#0d8174[&#12b8a6&lP&#4fe3c8&lF&#0d8174] &#12b8a6&m                 &r &#f28c28&lPumbo&#4fe3c8&lFilter&8 0.1.3-beta&8 · &#4fe3c8/pf&r &#4fe3c8&m                 ",
        ),
        (
            PROX,
            "0.2.5-beta",
            "/prox",
            "&#5a8a16[&#7fc21e&lP&#b9e84a&lX&#5a8a16] &#7fc21e&m                &r &#f28c28&lPumbo&#b9e84a&lProx&8 0.2.5-beta&8 · &#b9e84a/prox&r &#b9e84a&m                ",
        ),
        (
            PERMS,
            "1.0.2",
            "/pp",
            "&8[&#f28c28&lP&#ffd54f&lP&8] &#f28c28&m                    &r &#f28c28&lPumbo&#ffd54f&lPerms&8 1.0.2&8 · &#ffd54f/pp&r &#ffd54f&m                    ",
        ),
    ];
    for (plugin, version, root, expected) in cases {
        let ui = Ui::new(plugin);
        assert_eq!(ui.tag_width(), 26, "{}", plugin.name);
        assert_eq!(ui.room(), 294);
        same(&help_bar(&ui, version, root), expected);
    }
    // PumboPerms keeps the tag it has today
    assert_eq!(Ui::new(PERMS).tag().legacy(), style::tag_code("PumboPerms", style::accent::PERMS));
}

#[test]
fn tabasco_has_a_narrow_tag_and_a_flame_for_a_name() {
    let flame = "&#ffd23f&lT&#ffbc36&la&#ffa62c&lb&#ff9023&la&#ff7a1a&ls&#ff6a20&lc&#ff5a25&lo&#ff4b2a&lU&#ff3b30&lI";
    let ui = Ui::new(TABASCO).with_name(Line::parse(flame));
    assert_eq!(ui.tag_width(), 24);
    assert_eq!(ui.room(), 296);
    same(
        &help_bar(&ui, "0.1.0-beta", "/ui"),
        &format!(
            "&#b3202a[&#ff3b30&lU&#ff7a45&lI&#b3202a] &#ff3b30&m                  &r {flame}&8 0.1.0-beta&8 · &#ff7a45/ui&r &#ff7a45&m                  "
        ),
    );
    // without a name of its own: "Pumbo" orange, the rest light
    assert_eq!(Ui::new(AUTH).name().plain(), "PumboAuth");
    assert_eq!(Ui::new(AUTH).name().segments[0].style.color, Some(BRAND));
}

#[test]
fn colours_of_the_server_replace_the_palette() {
    let red = Palette { brackets: MUTED, dark: Color::Rgb(0xAA0000), light: Color::Rgb(0xFF0000), labels: LABEL };
    let ui = Ui::new(FILTER).with_palette(red);
    assert_eq!(ui.tag().legacy(), "&8[&#aa0000&lP&#ff0000&lF&8] ");
    assert_eq!(ui.bar(Line::new()).segments.last().map(|s| s.style.color), Some(Some(Color::Rgb(0xFF0000))));
}

mod panels {
    use super::{runs, same};
    use crate::lang::{Bundle, COMMON, Lang};
    use crate::rich::{Click, Line, Text};
    use crate::style;
    use crate::text::Args;
    use crate::ui::*;

    const PP: &str = "&8[&#f28c28&lP&#ffd54f&lP&8] ";
    /// Spaces as wide as a tag of 26 px: four plain ones and two bold ones.
    const IN: &str = "&r    &l  &r";

    fn lang(prefix: &str) -> Lang {
        let file = format!("prefix: \"{prefix}\"\ncheck: \"{{0}} for {{1}}: {{2}}\"\nlogged-in: Logged in.\n");
        let file: &'static str = Box::leak(file.into_boxed_str());
        let bundle = Bundle { name: "t", files: Box::leak(vec![("en", file)].into_boxed_slice()) };
        let (lang, w) = Lang::load(&[COMMON, bundle], "en", None);
        assert!(w.is_empty(), "{w:?}");
        lang
    }

    /// Every line of `text` shows the runs of the line of `expected` (`&` codes).
    #[track_caller]
    fn lines(text: &Text, expected: &[&str]) {
        let got: Vec<String> = text.lines.iter().map(Line::legacy).collect();
        assert_eq!(text.lines.len(), expected.len(), "{got:#?}");
        for (line, want) in text.lines.iter().zip(expected) {
            same(line, want);
        }
    }

    /// R3 of the mockups (`/pp groups`) as a panel of the kit: the rows start
    /// with spaces as wide as the tag. PumboPerms draws its views with code of
    /// its own and keeps its tag on every row.
    #[test]
    fn a_list_like_perms() {
        let ui = Ui::new(PERMS);
        let rows = [
            "  &8• &fadmin &8(&cAdmin&8) &#ffc27aWeight &f100",
            "  &8• &fmod &8(&9Mod&8) &#ffc27aWeight &f50",
            "  &8• &fvip &8(&6VIP&8) &#ffc27aWeight &f10",
            "  &8• &fbig &#ffc27aWeight &f0",
            "  &8• &fdefault &#ffc27aWeight &f0",
        ];
        let title = Line::parse("&#ffd54fGroups: &f5");
        let text = ui.panel(title, rows.iter().map(|r| Line::parse(r)).collect(), Line::new());
        let mut want = vec![format!(
            "{PP}&#f28c28&m                             &r &#ffd54fGroups: &f5&r &#ffd54f&m                             "
        )];
        want.extend(rows.iter().map(|r| format!("{IN}{r}")));
        want.push(format!(
            "{PP}&#f28c28&m                                    &#ffd54f&m                                    "
        ));
        lines(&text, &want.iter().map(String::as_str).collect::<Vec<_>>());
    }

    /// R4 of the mockups (`/pp group vip info`): fields, sections, items, as
    /// in [`a_list_like_perms`].
    #[test]
    fn a_view_like_perms() {
        let ui = Ui::new(PERMS);
        let rows = [
            "  &#ffc27aShown as: &6VIP",
            "  &#ffc27aWeight: &f10",
            "  &#ffc27aMembers: &f1",
            "  &#ffc27aTracks: &fdonor",
            "  &#ffd54fParent groups (1)",
            "    &8• &fdefault",
            "  &#ffd54fPermissions (3)",
            "    &8• &fchat.color &8= &cfalse &7(expires in 1d 23h)",
            "    &8• &fhomes.limit.3 &8= &atrue &7server=survival",
            "    &8• &fkit.vip &8= &atrue",
            "  &#ffd54fMeta (2)",
            "    &8• &#ffc27aprefix 10 &8= &6[VIP] ",
            "    &8• &#ffc27ashop.discount &8= &f10",
        ];
        let text =
            ui.panel(Line::parse("&#ffd54fGroup &fvip"), rows.iter().map(|r| Line::parse(r)).collect(), Line::new());
        assert_eq!(text.lines.len(), rows.len() + 2);
        same(
            &text.lines[0],
            &format!(
                "{PP}&#f28c28&m                             &r &#ffd54fGroup &fvip&r &#ffd54f&m                             "
            ),
        );
        same(&text.lines[6], &format!("{IN}    &8• &fdefault"));
    }

    /// R10 of the mockups (`permission check`): a reply of two lines gets
    /// bars, its first line is the title.
    #[test]
    fn a_reply_of_two_lines_is_a_panel() {
        let lang = lang(PP);
        let ui = Ui::new(PERMS);
        let args = Args::new().arg(style::value("kit.vip")).arg(style::value("Steve")).arg("&atrue&r");
        let mut text = style::title(&lang, style::accent::PERMS, "check", &args);
        text.push(Line::parse("&#ffc27a  decided by group &fvip&#ffc27a: &fkit.vip&#ffc27a "));
        lines(
            &ui.admin(&lang, text),
            &[
                &format!(
                    "{PP}&#f28c28&m                      &r &fkit.vip&#ffd54f for &fSteve&#ffd54f: &atrue&r &#ffd54f&m                      "
                ),
                &format!("{IN}&#ffc27a  decided by group &fvip&#ffc27a: &fkit.vip&#ffc27a "),
                &format!(
                    "{PP}&#f28c28&m                                    &#ffd54f&m                                    "
                ),
            ],
        );
    }

    /// A panel passed through [`Ui::admin`] (TabascoUI dresses every reply)
    /// stays as it is; one made by hand gets the tag on its bars and the
    /// indent on its rows.
    #[test]
    fn an_admin_reply_keeps_the_tag_off_the_rows_of_a_panel() {
        let ui = Ui::new(TABASCO);
        let lang = lang("");
        let rows = vec![ui.field_value("Teams", "tb_nalex"), ui.text_row(Line::parse("&aThe server has the same."))];
        let panel = ui.panel(Line::parse("&#ff7a45Player &fAlex"), rows.clone(), Line::new());
        assert_eq!(ui.admin(&lang, panel.clone()), panel);
        assert_eq!(panel.lines[1].plain(), "        Teams: tb_nalex");
        let bar = || style::bar(Line::new(), ui.room(), ui.palette.dark, ui.palette.light);
        let mut by_hand = Text::from(bar());
        by_hand.extend(Text { lines: rows.clone() });
        by_hand.push(bar());
        assert_eq!(ui.admin(&lang, by_hand), ui.panel(Line::new(), rows, Line::new()));
    }

    /// A line too long for the chat goes on under its text, not under the
    /// tag or the dot (`/ui export`, the path is one word of 216 px).
    #[test]
    fn a_long_line_goes_on_in_the_column_of_the_text() {
        let ui = Ui::new(TABASCO);
        let lang = lang("");
        let path = "export/tabasco-2026-11-13-221504.json";
        let long = || Text::parse(&format!("&aExported to &f{path}&a. The images stay in images/: copy them along."));
        let rest = "\n      The images stay in images/: copy them along.";
        let reply = ui.admin(&lang, long());
        assert_eq!(reply.plain(), format!("    • Exported to {path}.{rest}"));
        assert!(reply.lines.iter().all(|l| l.width() <= crate::rich::CHAT_WIDTH));
        // a message to a player after the dot, and its second line
        let mut said = long();
        said.push(Line::parse("&7second"));
        assert_eq!(ui.player(&lang, said).plain(), format!("    • Exported to {path}.{rest}\n      second"));
        // after the server's own prefix the client wraps it
        let own = self::lang("&#7cc0ffSkyBlock &8» ");
        assert_eq!(ui.player(&own, long()).lines.len(), 1);
    }

    #[test]
    fn one_line_stays_one_line_and_the_old_prefix_goes() {
        let ui = Ui::new(FILTER);
        // the prefix of the older look, still in an old message file
        let lang = lang("&#f28c28PumboFilter &8» ");
        let text = style::success(&lang, "logged-in", &Args::new());
        assert_eq!(text.plain(), "PumboFilter » Logged in.");
        let reply = ui.admin(&lang, text.clone());
        assert_eq!(reply.lines.len(), 1);
        same(&reply.lines[0], " &l   &#4fe3c8• &aLogged in.");
        // a reply that has its dot already gets no second one
        assert_eq!(ui.admin(&lang, reply.clone()), reply);
        assert!(ui.admin(&lang, Text::new()).is_empty());
        // a usage line keeps its click on every segment
        let usage = style::usage(&lang, ui.palette.light, "/pf attack <on|off|auto>");
        let line = &ui.admin(&lang, usage).lines[0];
        assert!(line.segments.iter().skip(3).all(|s| s.click == Some(Click::Suggest("/pf attack ".into()))));
        assert!(line.plain().starts_with("    • Usage: /pf attack"));
    }

    /// The look follows the kind of text, never whom it is about: a reply of
    /// one line is the line a player gets about himself, after the dot or the
    /// server's own prefix; the tag stays on the bars of panels.
    #[test]
    fn a_reply_of_one_line_looks_like_a_message_to_a_player() {
        let ui = Ui::new(TABASCO);
        for (prefix, shown) in [
            ("", "    • Logged in."),
            ("&#f28c28TabascoUI &8» ", "    • Logged in."),
            ("&#7cc0ffSkyBlock &8» ", "SkyBlock » Logged in."),
        ] {
            let lang = lang(prefix);
            let text = || style::success(&lang, "logged-in", &Args::new());
            assert_eq!(ui.admin(&lang, text()), ui.player(&lang, text()), "{prefix}");
            assert_eq!(ui.admin(&lang, text()).plain(), shown);
        }
        let panel = ui.admin(&lang("&#7cc0ffSkyBlock &8» "), Text::parse("&#ff7a45Title\n  &frow"));
        assert_eq!(panel.plain().lines().nth(1), Some("        row"));
        assert!(panel.lines[0].plain().starts_with("[UI] "));
    }

    #[test]
    fn a_wide_title_goes_under_a_plain_bar() {
        let ui = Ui::new(BANS);
        let title = Line::parse(&format!("&#c9a0ff{}", "Accounts sharing an address with Steve and more: 3"));
        assert!(title.width() * 4 > ui.room() * 3);
        let text = ui.panel(title, vec![Line::parse("  &8none")], Line::new());
        assert_eq!(text.lines.len(), 4);
        assert!(text.lines[0].segments.iter().skip(4).all(|s| s.style.strikethrough));
        assert!(text.lines[1].plain().starts_with("      Accounts sharing"));
    }

    /// S3 of the mockups: the three states of a bar with pages, an empty list.
    #[test]
    fn pages_and_an_empty_list() {
        let ui = Ui::new(BANS);
        let tag = "&#7340b3[&#a45cff&lP&#c9a0ff&lB&#7340b3] ";
        let bar = |middle: &str| {
            format!(
                "{tag}&#a45cff&m                              &r {middle}&r &#c9a0ff&m                              "
            )
        };
        same(&ui.bar(ui.pages(1, 3, "/banlist")), &bar("&8◀&r &f1/3 &#a45cff&l▶"));
        same(&ui.bar(ui.pages(2, 3, "/banlist")), &bar("&#a45cff&l◀&r &f2/3 &#a45cff&l▶"));
        same(&ui.bar(ui.pages(3, 3, "/banlist")), &bar("&#a45cff&l◀&r &f3/3 &8▶"));
        let middle = ui.pages(2, 3, "/banlist");
        assert_eq!(middle.segments[0].click, Some(Click::Run("/banlist 1".into())));
        assert_eq!(middle.segments[3].click, Some(Click::Run("/banlist 3".into())));
        assert_eq!(ui.pages(1, 3, "/banlist").segments[0].click, None);
        let empty = ui.panel(Line::parse("&#c9a0ffActive bans: &f0"), vec![Line::parse("  &8none")], Line::new());
        lines(
            &empty,
            &[
                &format!(
                    "{tag}&#a45cff&m                           &r &#c9a0ffActive bans: &f0&r &#c9a0ff&m                           "
                ),
                &format!("{IN}  &8none"),
                &format!(
                    "{tag}&#a45cff&m                                    &#c9a0ff&m                                    "
                ),
            ],
        );
    }

    /// S4 of the mockups: a message to a player starts where the text of a
    /// panel starts; the server's own prefix stands in place of the indent and
    /// the dot.
    #[test]
    fn messages_to_players_line_up_with_panels() {
        for plugin in [AUTH, TABASCO] {
            let ui = Ui::new(plugin);
            let lang = lang("");
            let said = ui.player(&lang, style::success(&lang, "logged-in", &Args::new()));
            let x = |l: &Line| l.segments.iter().take_while(|s| s.text != "Logged in.").map(|s| s.width()).sum::<u32>();
            assert_eq!(x(&said.lines[0]), ui.tag_width(), "{}", plugin.name);
            let admin = ui.admin(&lang, style::success(&lang, "logged-in", &Args::new()));
            assert_eq!(x(&said.lines[0]), x(&admin.lines[0]));
            assert_eq!(
                said.lines[0].segments.iter().find(|s| s.text == "• ").map(|s| s.style.color),
                Some(Some(ui.palette.light))
            );
        }
        let ui = Ui::new(AUTH);
        same(
            &ui.player(&lang(""), style::success(&lang(""), "logged-in", &Args::new())).lines[0],
            " &l   &#7cc0ff• &aLogged in.",
        );
        // the old standard prefix counts as empty, also the one of TabascoUI
        let old = lang("&#f28c28PumboAuth &8» ");
        assert_eq!(ui.player(&old, style::success(&old, "logged-in", &Args::new())).plain(), "    • Logged in.");
        let old = lang("&#f28c28TabascoUI &8» ");
        let tabasco = Ui::new(TABASCO).player(&old, style::success(&old, "logged-in", &Args::new()));
        assert_eq!(tabasco.plain(), "    • Logged in.");
        // the server's own prefix
        let own = lang("&#7cc0ffSkyBlock &8» ");
        let said = ui.player(&own, style::success(&own, "logged-in", &Args::new()));
        same(&said.lines[0], "&#7cc0ffSkyBlock &8» &aLogged in.");
        // a dot in another colour, the second line in the same column
        let two = Text::parse("&7one\n&7two");
        let said = ui.player_dot(&lang(""), two, crate::text::Color::Rgb(0xFF9F43));
        assert_eq!(said.lines[1].segments.iter().take_while(|s| s.text != "two").map(|s| s.width()).sum::<u32>(), 26);
        assert_eq!(runs(&said.lines[0])[2].1.color, Some(crate::text::Color::Rgb(0xFF9F43)));
    }

    #[test]
    fn the_console_gets_no_tag_and_no_bars() {
        let ui = Ui::new(FILTER);
        let lang = lang("&#f28c28PumboFilter &8» ");
        let panel = ui.panel(Line::parse("&#4fe3c8Stats"), vec![Line::parse("  &#9fe6d6Failed: &f208")], Line::new());
        assert_eq!(ui.console(&lang, panel).plain(), "Stats\n  Failed: 208");
        let paged = ui.panel(Line::parse("Bans: 23"), vec![], ui.pages(1, 3, "/banlist"));
        assert_eq!(ui.console(&lang, paged).plain(), "Bans: 23\n◀ 1/3 ▶");
        let reply = style::error(&lang, "logged-in", &Args::new());
        let console = ui.console(&lang, reply);
        assert_eq!(console.plain(), "Logged in.");
        assert!(console.lines[0].segments.iter().all(|s| s.style == crate::text::Style::default()));
        // the indent of a tag of 24 px goes too
        let ui = Ui::new(TABASCO);
        let panel = ui.panel(Line::parse("Player Alex"), vec![ui.field_value("Teams", "tb_nalex")], Line::new());
        assert_eq!(ui.console(&lang, panel).plain(), "Player Alex\n  Teams: tb_nalex");
    }
}

mod rows {
    use super::same;
    use crate::rich::{CHAT_WIDTH, Line, Segment};
    use crate::text::Color;
    use crate::ui::*;

    /// Pixels before the first segment with `text` (after the tag).
    fn x(line: &Line, text: &str) -> u32 {
        line.segments.iter().take_while(|s| !s.text.contains(text)).map(Segment::width).sum()
    }

    /// The rows of R4 of the mockups (`/pp group vip info`).
    #[test]
    fn fields_sections_items_like_perms() {
        let ui = Ui::new(PERMS);
        same(&ui.field("Shown as", Line::parse("&6VIP")), "&r  &#ffc27aShown as: &6VIP");
        same(&ui.field_value("Weight", "10"), "&r  &#ffc27aWeight: &f10");
        same(&ui.section("Parent groups", Some(1)), "&r  &#ffd54fParent groups (1)");
        same(&ui.item(4, ui.bullet(), Line::parse("&fdefault")), "&r    &8• &fdefault");
        same(&ui.none(4, "none"), "&r    &8none");
        same(&ui.text_row(Line::parse("&aThe server has the same.")), "&r  &aThe server has the same.");
    }

    #[test]
    fn meters_are_full_and_empty_only_at_the_ends() {
        assert_eq!(filled(96, 100, 10), 9);
        assert_eq!(filled(1, 100, 10), 1);
        assert_eq!(filled(100, 100, 10), 10);
        assert_eq!(filled(0, 100, 10), 0);
        assert_eq!(filled(5, 0, 10), 0);
        assert_eq!(filled(2, 3, 3), 2);
        let teal = Color::Rgb(0x12B8A6);
        same(&meter(&[teal], 96, 100, 10), "&#12b8a6■■■■■■■■■&8■");
        same(&meter(&[teal], 0, 1, 3), "&8■■■");
        // one colour per square, the last one repeating
        let flame = [Color::Rgb(0xFFD23F), Color::Rgb(0xFFC238)];
        same(&meter(&flame, 3, 12, 12), "&#ffd23f■&#ffc238■■&8■■■■■■■■■");
        assert_eq!(meter(&[teal], 4, 10, 10).width(), 60);
        // the marks of a row with a state have the widths of the client font
        assert_eq!(strip(teal).width(), 5);
        assert_eq!(dot(teal).width(), 5);
        assert_eq!(step(1, teal).width(), 10);
        assert_eq!(step(2, teal).text, "②");
    }

    fn history_row(ui: &Ui, color: u32, id: &str, kind: &str, reason: &str, state: &str) -> Vec<Line> {
        let c = Color::Rgb(color);
        vec![
            ui.item(2, strip(c), Line::new()),
            Line::parse(&format!("&f{id}")),
            Line::from(Segment::colored(kind, c)),
            Line::parse(&format!("&f{reason}")),
            Line::from(Segment::colored(state, c)),
        ]
    }

    /// B5 of the mockups: strip, number, kind, reason and state in columns.
    #[test]
    fn a_table_keeps_its_columns() {
        let ui = Ui::new(BANS);
        let columns = [column(17, 0), column(41, 4), column(88, 4), column(222, 4)];
        let rows = vec![
            history_row(&ui, 0xFF5470, "#42", "ban", "griefing", "6d 23h left"),
            history_row(&ui, 0xFF9F43, "#40", "mute", "spam in chat", "ended"),
            history_row(&ui, 0xFFD93D, "#31", "warning", "bad language", "13d left"),
            history_row(&ui, 0xC9A0FF, "#28", "kick", "afk in the arena", "3w ago"),
        ];
        let lines = ui.table(&columns, Some(3), rows);
        // the pixels of the mockup (the kind sits at 40: 6 px of spaces cannot be made)
        for line in &lines {
            assert_eq!(x(line, "#"), 17, "{}", line.plain());
            assert_eq!(x(line, "griefing").min(x(line, "spam")).min(x(line, "bad")).min(x(line, "afk")), 88);
            assert!([x(line, "left"), x(line, "ended"), x(line, "ago")].contains(&222), "{}", line.plain());
        }
        assert_eq!(x(&lines[0], "ban"), 40);
        assert_eq!(x(&lines[2], "warning"), 40);
        // numbers of other widths: every column still starts in one pixel
        let rows = vec![
            history_row(&ui, 0xFF5470, "#7", "ban", "x", "ended"),
            history_row(&ui, 0xFF5470, "#142", "warning", "spam", "ended"),
            history_row(&ui, 0xFF5470, "#1000", "mute", "caps", "ended"),
        ];
        let lines = ui.table(&columns, Some(3), rows);
        let kinds: Vec<u32> = lines.iter().zip(["ban", "warning", "mute"]).map(|(l, k)| x(l, k)).collect();
        assert!(kinds.iter().all(|k| *k == kinds[0]), "{kinds:?}");
        let states: Vec<u32> = lines.iter().map(|l| x(l, "ended")).collect();
        assert!(states.iter().all(|s| *s == 222), "{states:?}");
    }

    #[test]
    fn a_long_reason_is_cut_and_the_row_fits() {
        let ui = Ui::new(BANS);
        let columns = [column(17, 0), column(41, 4), column(88, 4), column(222, 4)];
        let long = "griefing the spawn and every house around it for a whole week";
        let rows = vec![history_row(&ui, 0xFF5470, "#42", "ban", long, "lifted by SomeVeryLongName1")];
        let line = &ui.table(&columns, Some(3), rows)[0];
        assert!(line.plain().contains("griefing the spawn") && line.plain().contains("..."), "{}", line.plain());
        assert_eq!(x(line, "lifted"), 222);
        assert!(ui.tag().width() + line.width() <= CHAT_WIDTH, "{}", line.width());
    }
}
