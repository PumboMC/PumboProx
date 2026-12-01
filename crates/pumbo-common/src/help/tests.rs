use super::*;
use crate::command::Sub;
use crate::lang::{Bundle, COMMON};

const PLUGIN: Bundle = Bundle {
    name: "test",
    files: &[
        (
            "en",
            "help-reload: \"Reloads the config\"\nhelp-ban: \"Bans a player\"\nhelp-ban-details: \"Example: /pumbobans ban Steve 1d\"\n",
        ),
        (
            "pl",
            "help-reload: \"Przeładowuje config\"\nhelp-ban: \"Banuje gracza\"\nhelp-ban-details: \"Przykład: /pumbobans ban Steve 1d\"\n",
        ),
    ],
};

fn lang(code: &str) -> Lang {
    Lang::load(&[COMMON, PLUGIN], code, None).0
}

/// 20 admin entries (`pumbo.auth.admin.cmdN`) and 2 for everyone.
fn big() -> Help {
    let mut help = Help::new("PumboAuth", style::accent::AUTH, "/pumboauth help").section("Admin");
    for i in 0..20 {
        help.push(
            Entry::new(format!("/pumboauth cmd{i}"), format!("Desc {i}"))
                .args(if i % 2 == 0 { "<nick>" } else { "" })
                .details(format!("Example {i}"))
                .permission(format!("pumbo.auth.admin.cmd{i}")),
        );
    }
    help.entry(Entry::new("/login", "Desc login").args("<password>")).entry(Entry::new("/logout", "Desc logout"))
}

fn all(_: &str) -> bool {
    true
}

/// Pixels before the description of a help line.
fn description_x(line: &Line) -> Option<u32> {
    let i = line.segments.iter().position(|s| s.text.starts_with("Desc"))?;
    Some(line.segments.iter().take(i).map(Segment::width).sum())
}

#[test]
fn pages_and_navigation() {
    let help = big();
    let en = lang("en");
    assert_eq!(help.page_count(all), 3);
    let first = help.chat(&en, 1, all);
    // header, 8 entries, footer
    assert_eq!(first.lines.len(), 10);
    assert_eq!(first.lines[0].plain(), "PumboAuth · Admin");
    assert_eq!(first.lines[0].segments[0].style.color, Some(BRAND));
    assert!(first.lines[1].plain().starts_with("/pumboauth cmd0 <nick>"));
    let footer = &first.lines[9];
    assert!(footer.plain().starts_with("◀ 1/3 ▶"), "{}", footer.plain());
    assert_eq!(footer.segments[0].click, None);
    assert_eq!(footer.segments[2].click, Some(Click::Run("/pumboauth help 2".into())));
    assert_eq!(footer.segments[2].hover.as_ref().map(Text::plain).as_deref(), Some("Next page"));

    let second = help.chat(&en, 2, all);
    let footer = second.lines.last().unwrap();
    assert_eq!(footer.segments[0].click, Some(Click::Run("/pumboauth help 1".into())));
    assert_eq!(footer.segments[2].click, Some(Click::Run("/pumboauth help 3".into())));

    // last page: the remaining 6, out of range pages go to the nearest one
    let last = help.chat(&en, 3, all);
    assert_eq!(last.lines.len(), 1 + 6 + 1);
    assert_eq!(help.chat(&en, 99, all), last);
    assert_eq!(help.chat(&en, 0, all), first);
    assert!(last.lines[7].segments[2].click.is_none());
}

#[test]
fn filters_by_permission() {
    let help = big();
    let en = lang("en");
    let player = |_: &str| false;
    assert_eq!(help.visible(player).len(), 2);
    assert_eq!(help.page_count(player), 1);
    let page = help.chat(&en, 1, player);
    let lines: Vec<String> = page.lines.iter().map(Line::plain).collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[1].starts_with("/login <password>"));
    assert!(lines[2].starts_with("/logout"));
    // one page: no arrows, only the hint
    assert_eq!(lines[3], "Hover a command for details, click to type it.");

    let some = |p: &str| p == "pumbo.auth.admin.cmd3";
    assert_eq!(
        help.visible(some).iter().map(|e| e.command.as_str()).collect::<Vec<_>>(),
        vec!["/pumboauth cmd3", "/login", "/logout"]
    );

    let nothing = Help::new("PumboAuth", style::accent::AUTH, "/pumboauth help")
        .entry(Entry::new("/x", "y").permission("pumbo.x"));
    assert_eq!(nothing.chat(&en, 1, player).plain(), "PumboAuth\nThere are no commands you can use.");
    assert_eq!(nothing.console(&en, player).plain(), "PumboAuth\nThere are no commands you can use.");
}

#[test]
fn entries_click_hover_and_align() {
    let help = big();
    let pl = lang("pl");
    let page = help.chat(&pl, 1, all);
    let entries = &page.lines[1..9];
    let xs: Vec<u32> = entries.iter().map(|l| description_x(l).unwrap()).collect();
    assert!(xs.iter().all(|x| *x == xs[0]), "{xs:?}");
    for line in entries {
        assert!(line.width() <= CHAT_WIDTH);
    }
    let with_args = &page.lines[1];
    assert!(with_args.segments.iter().all(|s| s.click == Some(Click::Suggest("/pumboauth cmd0 ".into()))));
    let without = &page.lines[2];
    assert!(without.segments.iter().all(|s| s.click == Some(Click::Suggest("/pumboauth cmd1".into()))));
    let hover = with_args.segments[0].hover.as_ref().unwrap().plain();
    assert_eq!(
        hover,
        "/pumboauth cmd0 <nick>\nDesc 0\nExample 0\n\nUprawnienie: pumbo.auth.admin.cmd0\nKliknij, żeby wpisać na czacie"
    );
    // command, required argument, description colours
    assert_eq!(with_args.segments[0].style.color, Some(style::COMMAND));
    assert_eq!(with_args.segments[1].style.color, Some(style::ARGUMENT));
    let footer = page.lines.last().unwrap();
    assert!(footer.width() <= CHAT_WIDTH, "{}", footer.width());
}

#[test]
fn long_lines_are_cut_but_the_tooltip_keeps_everything() {
    let en = lang("en");
    let long = "Changes the password of a player without asking for the old one";
    let help = Help::new("PumboAuth", style::accent::AUTH, "/pumboauth help")
        .entry(Entry::new("/pumboauth reload", "Reloads"))
        .entry(Entry::new("/pumboauth forcechangepassword", long).args("<nick> <password>"));
    let page = help.chat(&en, 1, all);
    let line = &page.lines[2];
    assert!(line.width() <= CHAT_WIDTH);
    assert!(line.plain().ends_with("..."));
    assert!(line.segments[0].hover.as_ref().unwrap().plain().contains(long));
    // the long command does not push the short one's description out
    let reload = &page.lines[1];
    let reload_x: u32 = reload.segments.iter().take_while(|s| !s.text.starts_with("Reloads")).map(Segment::width).sum();
    assert_eq!(reload_x, style::syntax("/pumboauth reload", style::accent::AUTH).width() + GAP);
}

#[test]
fn root_is_shown_once() {
    let pl = lang("pl");
    let help = Help::new("PumboAuth", style::accent::AUTH, "/pumboauth help")
        .section("Admin")
        .root("/pumboauth")
        .entry(Entry::new("/pumboauth reload", "Przeładowuje config"))
        .entry(Entry::new("/pumboauth unregister", "Usuwa konto gracza").args("<nick>"))
        .entry(Entry::new("/login", "Logowanie").args("<hasło>"));
    let page = help.chat(&pl, 1, all);
    assert_eq!(page.lines[0].plain(), "PumboAuth · Admin   /pumboauth");
    assert_eq!(page.lines[0].segments.last().unwrap().click, Some(Click::Suggest("/pumboauth ".into())));
    assert!(page.lines[1].plain().starts_with("reload "));
    assert!(page.lines[2].plain().starts_with("unregister <nick> "));
    assert!(page.lines[3].plain().starts_with("/login <hasło> "));
    let unregister = &page.lines[2];
    assert_eq!(unregister.segments[0].click, Some(Click::Suggest("/pumboauth unregister ".into())));
    let hover = unregister.segments[0].hover.as_ref().unwrap().plain();
    assert!(hover.starts_with("/pumboauth unregister <nick>\nUsuwa konto gracza\n"), "{hover}");
    // the console lists full commands
    assert!(help.console(&pl, all).plain().contains("\n  /pumboauth reload "));
}

#[test]
fn column_leaves_room_for_descriptions() {
    // aligning everything after the widest command would cut the first description
    let long = "Przeładowuje config i komunikaty";
    let help = Help::new("PumboAuth", style::accent::AUTH, "/pumboauth help")
        .root("/pumboauth")
        .entry(Entry::new("/pumboauth reload", long))
        .entry(Entry::new("/pumboauth unregister", "Usuwa konto gracza").args("<nick>"))
        .entry(Entry::new("/pumboauth forceregister", "Rejestruje konto gracza").args("<nick> <hasło>"));
    let page = help.chat(&lang("pl"), 1, all);
    let x = |i: usize, start: &str| -> u32 {
        page.lines[i].segments.iter().take_while(|s| !s.text.starts_with(start)).map(Segment::width).sum()
    };
    // reload and unregister share the column, forceregister follows its own command
    assert_eq!(x(1, "Przeładowuje"), x(2, "Usuwa"));
    assert_eq!(x(2, "Usuwa"), style::syntax("unregister <nick>", style::accent::AUTH).width() + GAP);
    assert_eq!(x(3, "Rejestruje"), style::syntax("forceregister <nick> <hasło>", style::accent::AUTH).width() + GAP);
    assert!(page.lines[1].plain().ends_with(long));
    assert!(page.lines.iter().all(|l| l.width() <= CHAT_WIDTH));
    assert_eq!(column(&[], CHAT_WIDTH), COLUMN_MAX + GAP);
    // nothing fits: the narrowest column
    assert_eq!(column(&[(10, 400), (50, 400)], CHAT_WIDTH), 10 + GAP);
}

#[test]
fn console_has_everything_without_colours() {
    let help = big();
    let en = lang("en");
    let text = help.console(&en, all);
    assert_eq!(text.lines.len(), 1 + 22);
    assert!(
        text.lines
            .iter()
            .flat_map(|l| &l.segments)
            .all(|s| { s.style == Style::default() && s.click.is_none() && s.hover.is_none() })
    );
    let plain = text.plain();
    let lines: Vec<&str> = plain.lines().collect();
    assert_eq!(lines[0], "PumboAuth · Admin");
    // the widest command is `/pumboauth cmd10 <nick>` (23 characters), then 3 spaces
    assert_eq!(lines[1], "  /pumboauth cmd0 <nick>    Desc 0");
    assert_eq!(lines[2], "  /pumboauth cmd1           Desc 1");
    let column = lines[1].find("Desc").unwrap();
    assert!(lines.iter().skip(1).all(|l| l.find("Desc") == Some(column)));
    assert!(!plain.contains('&') && !plain.contains("◀"));
}

#[test]
fn built_from_a_command_tree() {
    let tree = Commands::new("bans")
        .label("/pumbobans")
        .with(
            Sub::new("ban", "ban", ())
                .usage("<player> [time] [reason...]", 1)
                .description("help-ban")
                .details("help-ban-details"),
        )
        .with(Sub::new("reload", "admin.reload", ()).description("help-reload"));
    let pl = lang("pl");
    let help = Help::from_commands("PumboBans", style::accent::BANS, &tree, &pl);
    let ban = &help.entries()[0];
    assert_eq!(ban.command, "/pumbobans ban");
    assert_eq!(ban.args, "<player> [time] [reason...]");
    assert_eq!(ban.summary, "Banuje gracza");
    assert_eq!(ban.details, "Przykład: /pumbobans ban Steve 1d");
    assert_eq!(ban.permission.as_deref(), Some("pumbo.bans.ban"));
    assert_eq!(help.entries()[1].details, "");
    let page = help.chat(&pl, 1, all);
    assert_eq!(page.lines[0].plain(), "PumboBans   /pumbobans");
    assert!(page.lines[1].plain().starts_with("ban <player> [time] [reason...]"));
    let only_ban = |p: &str| p == "pumbo.bans.ban";
    assert_eq!(
        help.console(&pl, only_ban).plain(),
        "PumboBans   /pumbobans\n  /pumbobans ban <player> [time] [reason...]   Banuje gracza"
    );
}

#[test]
fn header_with_version_and_short_alias() {
    let tree = Commands::<()>::new("bans").label("/pumbobans").short_alias("/pb");
    let en = lang("en");
    let help = Help::from_commands("PumboBans", style::accent::BANS, &tree, &en).version("0.1.0").section("Admin");
    let header = &help.chat(&en, 1, all).lines[0];
    assert_eq!(header.plain(), "PumboBans 0.1.0 · Admin   /pumbobans /pb");
    assert_eq!((header.segments[1].text.as_str(), header.segments[1].style.color), ("Bans", Some(style::accent::BANS)));
    assert_eq!(header.segments[2].style.color, Some(MUTED));
    let alias = header.segments.last().unwrap();
    assert_eq!(alias.click, Some(Click::Suggest("/pb ".into())));
    assert!(help.console(&en, all).plain().starts_with("PumboBans 0.1.0 · Admin   /pumbobans /pb\n"));
}
