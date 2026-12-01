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
