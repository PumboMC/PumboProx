//! The help in the colours of a plugin, with a page per section (B1 and B2
//! of the chat UI mockups: the help of PumboBans).

use super::*;
use crate::lang::COMMON;
use crate::ui::{BANS, Ui};

fn runs(line: &Line) -> Vec<(String, Style)> {
    let mut out: Vec<(String, Style)> = Vec::new();
    for s in line.segments.iter().filter(|s| !s.text.is_empty()) {
        match out.last_mut() {
            Some((text, style)) if *style == s.style => text.push_str(&s.text),
            _ => out.push((s.text.clone(), s.style)),
        }
    }
    out
}

#[track_caller]
fn same(line: &Line, expected: &str) {
    assert_eq!(runs(line), runs(&Line::parse(expected)), "\n got: {}\nwant: {expected}", line.legacy());
}

const TAG: &str = "&#7340b3[&#a45cff&lP&#c9a0ff&lB&#7340b3] ";
const RED: Color = Color::Rgb(0xFF5470);

fn pumpkin(node: &str) -> String {
    node.replacen("pumbo.bans.", "pumbobans:", 1)
}

fn help() -> Help {
    let ui = Ui::new(BANS);
    Help::new("PumboBans", BANS.palette.light, "/pb help")
        .version("0.1.3-beta")
        .root("/pb")
        .per_page(usize::MAX)
        .tag(ui.tag(), Line::parse("&8> "))
        .whole_descriptions()
        .framed()
        .palette(ui.palette)
        .permission_names(pumpkin)
        .entry(
            Entry::new("/ban", "Ban a player")
                .args("<player> [time] [reason|#template] [-s] [-f]")
                .label("ban <player> [time] [reason]")
                .details("Without a time the ban is permanent.")
                .permission("pumbo.bans.ban")
                .color(RED)
                .page("Punish"),
        )
        .entry(
            Entry::new("/unban", "Lift a ban")
                .args("<player|ip|#id> [-s]")
                .label("unban <player|ip|#id>")
                .page("Punish"),
        )
        .entry(Entry::new("/pb info", "One punishment in detail").args("<#id>").page("Look up"))
        .entry(
            Entry::new("/pb reload", "Reload config and messages")
                .permission("pumbo.bans.admin.reload")
                .page("Look up"),
        )
}

#[test]
fn bars_rows_and_pages_in_the_palette() {
    let (en, _) = Lang::load(&[COMMON], "en", None);
    let all = |_: &str| true;
    let help = help();
    assert_eq!(help.page_count(all), 2);
    let first = help.chat(&en, 1, all);
    assert_eq!(first.lines.len(), 4);
    same(
        &first.lines[0],
        &format!(
            "{TAG}&#a45cff&m                 &r &#f28c28&lPumbo&#c9a0ff&lBans&8 0.1.3-beta&8 · &#c9a0ff/pb&r &#c9a0ff&m                 "
        ),
    );
    // the row: spaces as wide as the tag, the marker, the short syntax in its
    // own colour, the description in its column
    let ban = &first.lines[1];
    let shown: String = ban.plain();
    assert!(shown.starts_with("      > ban <player> [time] [reason]") && shown.ends_with("Ban a player"), "{shown}");
    assert_eq!(ban.segments.iter().take(2).map(Segment::width).sum::<u32>(), Ui::new(BANS).tag_width());
    assert!(ban.segments.iter().any(|s| s.text.starts_with("ban ") && s.style.color == Some(RED)));
    assert!(ban.segments.iter().skip(3).all(|s| s.click == Some(Click::Suggest("/ban ".into()))));
    let hover = ban.segments.last().unwrap().hover.as_ref().unwrap();
    assert_eq!(
        hover.plain(),
        "/ban <player> [time] [reason|#template] [-s] [-f]\\nBan a player\\nWithout a time the ban is permanent.\\n\\nPermission: pumbobans:ban\\nClick to type it in chat"
            .replace("\\n", "\n")
    );
    assert_eq!(hover.lines[0].segments[0].style.color, Some(RED));
    // the page name and the arrows in the bottom bar, the active arrow dark
    same(
        &first.lines[3],
        &format!(
            "{TAG}&#a45cff&m                         &r &#c9a0ffPunish&r  &8◀&r &f1/2 &#a45cff&l▶&r &#c9a0ff&m                         "
        ),
    );
    let next = first.lines[3].segments.iter().find(|s| s.text == "▶").unwrap();
    assert_eq!(next.click, Some(Click::Run("/pb help 2".into())));
    assert_eq!(next.hover.as_ref().map(Text::plain).as_deref(), Some("Next page"));
    let second = help.chat(&en, 2, all);
    assert!(second.lines[1].plain().starts_with("      > info <#id>"));
    assert!(second.lines.last().unwrap().plain().contains("Look up  ◀ 2/2 ▶"));
    // a sender who sees no entry of a page does not get the page
    let some = |p: &str| p != "pumbo.bans.ban";
    assert_eq!(help.page_count(some), 2);
    let none = |_: &str| false;
    assert_eq!(help.page_count(none), 2, "the entries without a permission stay");
    // nothing to show: the hint between the two bars
    let empty = Help::new("PumboBans", BANS.palette.light, "/pb help")
        .framed()
        .palette(BANS.palette)
        .tag(Ui::new(BANS).tag(), Line::parse("&8> "))
        .entry(Entry::new("/pb reload", "Reload").permission("pumbo.bans.admin.reload"));
    let page = empty.chat(&en, 1, none);
    assert_eq!(page.lines.len(), 3);
    assert_eq!(page.lines[1].plain(), "      There are no commands you can use.");
    assert!(page.lines[2].segments.iter().skip(4).all(|s| s.style.strikethrough));
}

/// Without a palette (PumboPerms) the tag stands in front of every line.
#[test]
fn without_a_palette_every_line_has_the_tag() {
    let (en, _) = Lang::load(&[COMMON], "en", None);
    let tag = Line::parse(&style::tag_code("PumboPerms", style::accent::PERMS));
    let help = Help::new("PumboPerms", style::accent::PERMS, "/pp help")
        .root("/pp")
        .per_page(usize::MAX)
        .tag(tag, Line::parse("&8> "))
        .whole_descriptions()
        .framed()
        .entry(Entry::new("/pp user", "Look up a user").args("<player>"))
        .entry(Entry::new("/pp group", "Look up a group").args("<group>"));
    let page = help.chat(&en, 1, |_: &str| true);
    assert_eq!(page.lines.len(), 4);
    assert!(page.lines.iter().all(|l| l.plain().starts_with("[PP] ")), "{}", page.plain());
    assert!(page.lines[1].plain().starts_with("[PP] > user <player>"));
}

#[test]
fn one_page_has_a_plain_bottom_bar() {
    let (en, _) = Lang::load(&[COMMON], "en", None);
    let ui = Ui::new(BANS);
    let help = Help::new("PumboBans", ui.palette.light, "/pb help")
        .root("/pb")
        .per_page(usize::MAX)
        .tag(ui.tag(), Line::parse("&8> "))
        .framed()
        .palette(ui.palette)
        .entry(Entry::new("/pb reload", "Reload config and messages"));
    let page = help.chat(&en, 1, |_: &str| true);
    same(
        page.lines.last().unwrap(),
        &format!("{TAG}&#a45cff&m                                    &#c9a0ff&m                                    "),
    );
}
