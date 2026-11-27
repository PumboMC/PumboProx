//! Solo steps on a lone Pumpkin: J1 to J10.

use super::*;

// ------------------------------------------------------------------ solo

pub(super) async fn j1(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let lines = ask(&mut admin, "pp info").await?;
    admin.close().await;
    match lines.iter().any(|x| x.contains("permission attachments")) {
        true => Ok(()),
        false => Err(format!("/pp info shows no attachment mode: {lines:?}")),
    }
}

pub(super) async fn j2(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    // `/pp user <nick>` finds only players who joined once.
    let mut moderator = l.bot(MODERATOR).await?;
    until_joined(&mut moderator).await?;
    for line in [
        "pp creategroup mod".to_string(),
        "pp group mod permission set pumbo.bans.* true".into(),
        format!("pp user {MODERATOR} parent add mod"),
        "pp creategroup vip".into(),
        "pp group vip permission set pumbo.bans.exempt.ban true".into(),
        "pp creategroup helper".into(),
        "pp group helper permission set pumbo.bans.limit.helper true".into(),
    ] {
        must_run(&mut admin, &line).await?;
    }
    pump(&mut moderator, 500, |_| false).await?;
    let mut op = l.bot(OP).await?;
    let lines = ask(&mut moderator, &format!("pb ban {OP} test")).await?;
    if denied(&lines) || !banned(&mut op).await? {
        return Err(format!(
            "the ban did not reach {OP} (op 3 outside vip): {lines:?}"
        ));
    }
    must_run(&mut moderator, &format!("pb unban {OP}")).await?;
    if check_true(&mut admin, OP, "pumbo.bans.limit.helper").await? {
        return Err(format!("{OP} has the limits of helper"));
    }
    moderator.close().await;
    admin.close().await;
    Ok(())
}

pub(super) async fn j3(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut moderator = l.bot(MODERATOR).await?;
    let node = "minecraft:command.gamemode";
    must_run(
        &mut admin,
        &format!("pp user {MODERATOR} permission set {node} true"),
    )
    .await?;
    pump(&mut moderator, 1000, |_| false).await?;
    must_run(&mut moderator, "gamemode creative").await?;
    let unset = format!("pp user {MODERATOR} permission unset {node}");
    let (_, sent) = tokio::join!(moderator.close(), admin.command(&unset));
    sent.map_err(|e| e.to_string())?;
    pump(&mut admin, 1000, |_| false).await?;
    let mut moderator = l.bot(MODERATOR).await?;
    must_fail(&mut moderator, "gamemode creative").await?;
    moderator.close().await;
    admin.close().await;
    Ok(())
}

pub(super) async fn j4(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut moderator = l.bot(MODERATOR).await?;
    let node = "minecraft:command.gamemode";
    must_run(
        &mut admin,
        &format!("pp user {MODERATOR} permission set {node} true"),
    )
    .await?;
    pump(&mut moderator, 1000, |_| false).await?;
    must_run(&mut moderator, "gamemode creative").await?;
    moderator.close().await;
    must_run(
        &mut admin,
        &format!("pp user {MODERATOR} permission unset {node}"),
    )
    .await?;
    ask(&mut admin, "plugin unload pumboperms").await?;
    // Pumpkin 0.2.0 loads a file named by one word from its working
    // directory; the script puts a copy there.
    let variant = match std::env::var("PUMBO_PROTOCOL").as_deref() {
        Ok("776") => "26.2",
        _ => "26.3",
    };
    ask(
        &mut admin,
        &format!("plugin load PumboPerms-{variant}.wasm"),
    )
    .await?;
    idle(&mut [&mut admin], 2).await?;
    let lines = ask(&mut admin, "pp info").await?;
    if !lines.iter().any(|l| l.contains("Platform")) {
        return Err(format!("PumboPerms did not load again: {lines:?}"));
    }
    let mut moderator = l.bot(MODERATOR).await?;
    must_fail(&mut moderator, "gamemode creative").await?;
    moderator.close().await;
    admin.close().await;
    Ok(())
}

pub(super) async fn j5(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut vip = l.bot(VIP).await?;
    ask(&mut admin, "pp creategroup vip").await?;
    must_run(
        &mut admin,
        "pp group vip permission set minecraft:command.gamemode true",
    )
    .await?;
    must_run(&mut admin, "tick freeze").await?;
    let result = async {
        must_run(&mut admin, &format!("pp user {VIP} parent addtemp vip 10s")).await?;
        pump(&mut vip, 1000, |_| false).await?;
        must_run(&mut vip, "gamemode creative").await?;
        idle(&mut [&mut admin, &mut vip], 12).await?;
        ask(&mut vip, "pp help").await?;
        must_fail(&mut vip, "gamemode creative").await
    }
    .await;
    ask(&mut admin, "tick unfreeze").await?;
    vip.close().await;
    admin.close().await;
    result
}

pub(super) async fn j6(l: &Live) -> Step {
    let mut plain = l.bot(PLAIN).await?;
    pump(&mut plain, 2000, |_| false).await?;
    let (at, teleports) = (plain.position, plain.teleports);
    must_fail(&mut plain, &format!("execute run tp {PLAIN} 0 200 0")).await?;
    must_fail(&mut plain, "execute run banip 1.2.3.4").await?;
    pump(&mut plain, 1000, |_| false).await?;
    if plain.teleports != teleports || plain.position != at {
        return Err(format!("{PLAIN} moved: {at:?} -> {:?}", plain.position));
    }
    plain.close().await;
    Ok(())
}

/// Tab completion on Pumpkin: `/pp` is a command of its own (Pumpkin 0.2.0
/// suggests nothing right after an alias), its arguments have names, and a
/// complete command offers nothing more. A short form (`/pp u`) runs and
/// completes, and `/pp editor` gets PumboPerms' answer, not Pumpkin's error.
/// Before J4: a command registered again keeps Pumpkin's old argument nodes,
/// which ask the unloaded plugin.
pub(super) async fn j7(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let has = |got: &[String], want: &[&str]| want.iter().all(|w| got.iter().any(|s| s == w));
    let first = suggest(&mut admin, "/pp ").await?;
    if !has(&first, &["user", "group", "track"]) {
        return Err(format!("/pp <TAB> gave {first:?}"));
    }
    let user = suggest(&mut admin, &format!("/pp user {ADMIN} ")).await?;
    if !has(&user, &["info", "permission", "parent", "meta", "promote"]) {
        return Err(format!("/pp user {ADMIN} <TAB> gave {user:?}"));
    }
    let names = suggest(&mut admin, "/pp user PpAd").await?;
    if names != [ADMIN] {
        return Err(format!("/pp user PpAd<TAB> gave {names:?}"));
    }
    let done = suggest(&mut admin, "/pp track x create ").await?;
    if !done.is_empty() {
        return Err(format!("/pp track x create <TAB> gave {done:?}"));
    }
    // Other names of words go to PumboPerms with the rest of the line.
    let short = ask(&mut admin, &format!("pp u {ADMIN} info")).await?;
    if !short.iter().any(|m| m.contains("UUID")) {
        return Err(format!("/pp u {ADMIN} info gave {short:?}"));
    }
    let names = suggest(&mut admin, "/pp u PpAd").await?;
    if names != [ADMIN] {
        return Err(format!("/pp u PpAd<TAB> gave {names:?}"));
    }
    let editor = ask(&mut admin, "pp editor").await?;
    if !editor.iter().any(|m| m.contains("editor")) || denied(&editor) {
        return Err(format!("/pp editor gave {editor:?}"));
    }
    admin.close().await;
    Ok(())
}

/// J8, first half on the released 0.1.2-beta: groups with weight, prefix,
/// inheritance and a node, a track, and a player with a rank, a temporary
/// rank and meta.
pub(super) async fn j8a(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    // `/pp user <nick>` finds only players who joined once.
    let mut moderator = l.bot(MODERATOR).await?;
    until_joined(&mut moderator).await?;
    for line in [
        "pp creategroup helper".to_string(),
        "pp creategroup mod".into(),
        "pp group mod setweight 20".into(),
        "pp group mod permission set pumbo.bans.* true".into(),
        "pp group mod parent add helper".into(),
        "pp group mod meta setprefix 50 &c[Mod]".into(),
        "pp createtrack staff".into(),
        "pp track staff append helper".into(),
        "pp track staff append mod".into(),
        format!("pp user {MODERATOR} parent add mod"),
        format!("pp user {MODERATOR} parent addtemp helper 30d"),
        format!("pp user {MODERATOR} meta set color red"),
    ] {
        must_run(&mut admin, &line).await?;
    }
    j8_same(&mut admin).await?;
    moderator.close().await;
    admin.close().await;
    Ok(())
}

/// J8, second half on this build with the same database: everything is there.
pub(super) async fn j8b(l: &Live) -> Step {
    l.wait_log("", "schema 1 -> 2", 30).await?;
    let mut admin = l.bot(ADMIN).await?;
    j8_same(&mut admin).await?;
    admin.close().await;
    Ok(())
}

async fn j8_same(admin: &mut Player) -> Step {
    for node in ["group.mod", "group.helper", "pumbo.bans.ban"] {
        if !check_true(admin, MODERATOR, node).await? {
            return Err(format!("{MODERATOR} has no {node}"));
        }
    }
    let text = |lines: Vec<String>| lines.join("\n");
    let track = text(ask(admin, "pp track staff info").await?);
    if !(track.contains("1. helper") && track.contains("2. mod")) {
        return Err(format!("the track staff is not helper, mod: {track}"));
    }
    let group = text(ask(admin, "pp group mod info").await?);
    if !(group
        .lines()
        .any(|l| l.contains("Weight") && l.contains("20"))
        && group.contains("[Mod]"))
    {
        return Err(format!("mod lost its weight or prefix: {group}"));
    }
    let user = text(ask(admin, &format!("pp user {MODERATOR} meta info")).await?);
    if !(user.contains("color") && user.contains("red")) {
        return Err(format!("{MODERATOR} lost the meta color: {user}"));
    }
    Ok(())
}

/// A lone Pumpkin with a database of `NAMES` names and `max_memory_mb = 64`
/// for PumboPerms (the script writes both): the database opens, the last
/// name resolves and no Wasm call fails.
pub(super) async fn j10(l: &Live) -> Step {
    print_opened(l, "J10", "server").await?;
    let mut admin = l.bot(ADMIN).await?;
    last_name_found(&mut admin).await?;
    admin.close().await;
    l.no_plugin_errors(&[0])
}
