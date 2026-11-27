//! Network steps a player sees in the normal work of the network.

use super::*;

// ------------------------------------------------------------------ network

/// The proxy part of N1, for a network without PumboBridge.
pub(super) async fn n1p(l: &Live) -> Step {
    l.wait_log("proxy", "PumboPerms", 60).await?;
    l.wait_log("proxy", "loaded", 60).await
}

pub(super) async fn n1(l: &Live) -> Step {
    n1p(l).await?;
    for s in ["lobby", "survival"] {
        l.wait_log(s, "stepped back", 60).await?;
        l.wait_log(s, "the bridge writes the permissions", 60)
            .await?;
    }
    Ok(())
}

pub(super) async fn n2(l: &Live) -> Step {
    tokio::time::sleep(Duration::from_secs(40)).await;
    for s in ["lobby", "survival"] {
        l.log_lacks(s, "takes over the permissions here again")?;
    }
    l.log_lacks("proxy", "TooLarge")
}

pub(super) async fn n3(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    // `/pp user <nick>` finds only players who joined once.
    let mut victim = l.on_survival(VICTIM).await?;
    must_run(&mut admin, "pp group mod permission set pumbo.bans.* true").await?;
    must_run(
        &mut admin,
        "pp group mod permission set pumbo.bans.exempt.* false",
    )
    .await?;
    must_run(&mut admin, &format!("pp user {VICTIM} parent add mod")).await?;
    let mut moderator = l.on_survival(MODERATOR).await?;
    pump(&mut victim, 500, |_| false).await?;
    let lines = ask(&mut moderator, &format!("pb ban {VICTIM} test")).await?;
    if denied(&lines) || !banned(&mut victim).await? {
        return Err(format!("the ban did not reach {VICTIM}: {lines:?}"));
    }
    must_run(&mut moderator, &format!("pb unban {VICTIM}")).await?;
    victim.close().await;
    moderator.close().await;
    admin.close().await;
    Ok(())
}

pub(super) async fn n4(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut moderator = l.on_survival(MODERATOR).await?;
    let tree = l.tree_shows_rights("N4");
    if tree && !tree_has(&moderator, "tempban") {
        return Err(format!("{MODERATOR} has no /ban before the change"));
    }
    let trees = saw(&moderator, Phase::Play, PacketKind::Commands);
    must_run(
        &mut admin,
        &format!("pp user {MODERATOR} parent remove mod"),
    )
    .await?;
    // PumboBridge sends the command list again once the change is set.
    let fresh = pump(&mut moderator, 2000, |p| {
        saw(p, Phase::Play, PacketKind::Commands) > trees && !(tree && tree_has(p, "tempban"))
    })
    .await?;
    if !fresh {
        return Err(match tree {
            true => format!("{MODERATOR} still has /ban 2 s after the change"),
            false => format!("{MODERATOR} got no command list 2 s after the change"),
        });
    }
    must_fail(&mut moderator, &format!("pb ban {VICTIM} test")).await?;
    moderator.close().await;
    admin.close().await;
    Ok(())
}

pub(super) async fn n5(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut moderator = l.on_survival(MODERATOR).await?;
    let done = "pumbo-perms reloaded";
    let lines = ask_for(&mut admin, "prox plugins reload pumbo-perms", done, 30).await?;
    if !lines.iter().any(|m| m.contains(done)) {
        return Err(format!("the reload was not confirmed: {lines:?}"));
    }
    // Online through the restart: the tree never offers /ban.
    let tree = l.tree_shows_rights("N5");
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < until {
        pump(&mut admin, 100, |_| false).await?;
        if pump(&mut moderator, 100, |p| tree && tree_has(p, "tempban")).await? {
            return Err(format!("{MODERATOR} got /ban back during the reload"));
        }
    }
    must_fail(&mut moderator, &format!("pb ban {VICTIM} test")).await?;
    // A reload is not an outage: the proxy does not warn that the provider is down.
    l.log_lacks("proxy", "players online keep their permissions")?;
    moderator.close().await;
    admin.close().await;
    Ok(())
}

pub(super) async fn n5b(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut moderator = l.on_survival(MODERATOR).await?;
    ask(&mut admin, "prox plugins unload pumbo-perms").await?;
    idle(&mut [&mut admin, &mut moderator], 40).await?;
    let result = async {
        for s in ["lobby", "survival"] {
            l.log_lacks(s, "takes over the permissions here again")?;
        }
        if l.tree_shows_rights("N5b") && tree_has(&moderator, "tempban") {
            return Err(format!("{MODERATOR} got /ban back with the provider down"));
        }
        must_fail(&mut moderator, &format!("pb ban {VICTIM} test")).await?;
        match l.bot(STRANGER).await {
            Ok(p) => {
                p.close().await;
                Err(format!("{STRANGER} joined with the provider down"))
            }
            Err(e) if e.contains("temporarily unavailable") => Ok(()),
            Err(e) => Err(format!("{STRANGER} refused for another reason: {e}")),
        }
    }
    .await;
    // The next step logs in at once: wait until the provider runs again.
    let done = "pumbo-perms loaded";
    let lines = ask_for(&mut admin, "prox plugins load pumbo-perms", done, 30).await?;
    if !lines.iter().any(|m| m.contains(done)) {
        return Err(format!("the load was not confirmed: {lines:?}"));
    }
    moderator.close().await;
    admin.close().await;
    result
}

pub(super) async fn n6(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut vip = l.on_survival(VIP).await?;
    must_run(&mut admin, &format!("pp user {VIP} parent addtemp vip 15s")).await?;
    pump(&mut vip, 1000, |_| false).await?;
    must_run(&mut vip, "gamemode creative").await?;
    idle(&mut [&mut admin, &mut vip], 17).await?;
    must_fail(&mut vip, "gamemode creative").await?;
    if check_true(&mut admin, VIP, "group.vip").await? {
        return Err(format!("{VIP} is still in vip after 17 s"));
    }
    vip.close().await;
    admin.close().await;
    Ok(())
}

pub(super) async fn n8(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let pending = l.bot(PENDING).await?;
    if check_true(&mut admin, PENDING, "group.mod").await? {
        return Err(format!("{PENDING} (offline account) got mod"));
    }
    l.wait_log(
        "proxy",
        &format!("{PENDING} joined with an offline-mode account"),
        5,
    )
    .await?;
    pending.close().await;
    admin.close().await;
    Ok(())
}

/// Tab completion of `/pp` on the proxy: subcommands for the first word,
/// only those the player may use, then names of online players, groups and
/// permission nodes.
pub(super) async fn n9(l: &Live) -> Step {
    // 3 connections a second from one address, and N8 just joined two.
    tokio::time::sleep(Duration::from_secs(1)).await;
    let mut admin = l.bot(ADMIN).await?;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let mut online = l.bot(VICTIM).await?;
    pump(&mut online, 500, |_| false).await?;
    let first = suggest(&mut admin, "/pp ").await?;
    if !["user", "group", "track"]
        .iter()
        .all(|w| first.iter().any(|s| s == w))
        || first.iter().any(|s| s == ADMIN || s == VICTIM)
    {
        return Err(format!("/pp <TAB> gave {first:?}"));
    }
    let users = suggest(&mut admin, "/pp user ").await?;
    if !users.iter().any(|s| s == VICTIM) {
        return Err(format!("/pp user <TAB> gave {users:?}"));
    }
    let groups = suggest(&mut admin, &format!("/pp user {VICTIM} parent add ")).await?;
    if !["mod", "vip"].iter().all(|g| groups.iter().any(|s| s == g)) {
        return Err(format!(
            "/pp user {VICTIM} parent add <TAB> gave {groups:?}"
        ));
    }
    let nodes = suggest(
        &mut admin,
        &format!("/pp user {VICTIM} permission set minecraft:command.game"),
    )
    .await?;
    if !nodes.iter().any(|s| s == "minecraft:command.gamemode") {
        return Err(format!(
            "/pp user {VICTIM} permission set <TAB> gave {nodes:?}"
        ));
    }
    let node = "pumbo.perms.user.info";
    must_run(
        &mut admin,
        &format!("pp user {VICTIM} permission set {node} true"),
    )
    .await?;
    let mut limited = Vec::new();
    for _ in 0..10 {
        limited = suggest(&mut online, "/pp ").await?;
        limited.sort();
        if limited == ["help", "user"] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    must_run(
        &mut admin,
        &format!("pp user {VICTIM} permission unset {node}"),
    )
    .await?;
    if limited != ["help", "user"] {
        return Err(format!("/pp <TAB> with only {node} gave {limited:?}"));
    }
    online.close().await;
    admin.close().await;
    Ok(())
}

/// `/tick freeze` on survival stops Pumpkin's plugin tasks, PumboBridge's
/// too; its handler of each server list ping answers the proxy instead. The
/// proxy keeps the bridge through 20 s of pings, and after `/tick unfreeze`
/// the bridge is still connected.
pub(super) async fn n15(l: &Live) -> Step {
    let (proxy_from, survival_from) = (l.log("proxy").len(), l.log("survival").len());
    let mut admin = l.bot(ADMIN).await?;
    let mut op = l.on_survival(OP).await?;
    must_run(&mut op, "tick freeze").await?;
    // The proxy answers a ping to its own port itself; survival listens on the proxy's port + 2 (dev-network.sh).
    let survival = SocketAddr::new(l.addr.ip(), l.addr.port() + 2);
    let pinged = async {
        for _ in 0..20 {
            pumbo_testclient::status(survival, l.module.clone())
                .await
                .map_err(|e| format!("server list ping of survival: {e}"))?;
            idle(&mut [&mut admin, &mut op], 1).await?;
        }
        Ok::<(), String>(())
    }
    .await;
    ask(&mut op, "tick unfreeze").await?;
    pinged?;
    let new = |who: &str, from: usize| l.log(who).get(from..).unwrap_or_default().to_string();
    if !new("survival", survival_from).contains("ticks are frozen") {
        return Err("PumboBridge on survival did not see the frozen ticks".into());
    }
    if let Some(line) = new("proxy", proxy_from)
        .lines()
        .find(|l| l.contains("bridge on survival closed"))
    {
        return Err(format!("the proxy dropped the frozen bridge: {line}"));
    }
    l.wait_log_after("survival", survival_from, "the bridge works again", 10)
        .await?;
    let rows = ask(&mut admin, "prox bridge").await?;
    if !rows
        .iter()
        .flat_map(|m| m.lines())
        .any(|r| r.contains("survival") && r.contains("connected"))
    {
        return Err(format!("/prox bridge after /tick unfreeze: {rows:?}"));
    }
    op.close().await;
    admin.close().await;
    Ok(())
}

/// Re-import of a changed `permissions.yml` after an admin built a track,
/// an inheritance and a weight on its groups: all three stay.
pub(super) async fn n7(l: &Live) -> Step {
    let mut admin = l.bot(ADMIN).await?;
    let mut slowest = Duration::ZERO;
    for line in [
        "pp createtrack ranks",
        "pp track ranks append helper",
        "pp track ranks append builder",
        "pp track ranks append mod",
        "pp creategroup trial",
        "pp group trial parent add builder",
        "pp group builder setweight 20",
    ] {
        let started = tokio::time::Instant::now();
        must_run(&mut admin, line).await?;
        slowest = slowest.max(started.elapsed());
    }
    // `ask` waits 400 ms after the answer; the rest is the change and the round trip.
    let answer = slowest.saturating_sub(Duration::from_millis(400));
    println!(
        "N7: the slowest /pp change was answered in {} ms",
        answer.as_millis()
    );
    let file = l.dir.join("proxy/permissions.yml");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let changed = text.replacen(
        "  builder: {}",
        "  builder: { permissions: [\"minecraft:command.list\"] }",
        1,
    );
    if changed == text {
        return Err("permissions.yml has no \"  builder: {}\" line".into());
    }
    std::fs::write(&file, changed).map_err(|e| e.to_string())?;
    // The host reads the file again and hands it to the running PumboPerms,
    // and to the restarted one at its start: each says the file changed.
    let from = l.log("proxy").len();
    ask(&mut admin, "prox reload").await?;
    l.wait_log_after("proxy", from, "changed since it was imported", 30)
        .await?;
    let from2 = l.log("proxy").len();
    ask_for(
        &mut admin,
        "prox plugins reload pumbo-perms",
        "pumbo-perms reloaded",
        30,
    )
    .await?;
    l.wait_log_after("proxy", from2, "changed since it was imported", 30)
        .await?;
    // The answer to a large import comes after the import finishes.
    let lines = ask_for(&mut admin, "pp import run file", "Imported file", 60).await?;
    if !lines.iter().any(|m| m.contains("Imported file")) {
        return Err(format!("the re-import did not run: {lines:?}"));
    }
    ranks_kept(&mut admin).await?;
    admin.close().await;
    Ok(())
}

pub(super) async fn n14(l: &Live) -> Step {
    let mut slow = l.bot(SLOW).await?;
    let mut victim = l.on_survival(VICTIM).await?;
    // The set for survival waits 30 s in the bridge; the login takes 35 s.
    slow.hold_configuration(Duration::from_secs(35));
    let logins = slow.logins.len();
    slow.command("server survival")
        .await
        .map_err(|e| e.to_string())?;
    let mut joined = false;
    for _ in 0..60 {
        joined = pump(&mut slow, 1000, |p| p.logins.len() > logins).await?;
        pump(&mut victim, 50, |_| false).await?;
        if joined {
            break;
        }
    }
    if !joined {
        return Err(format!(
            "{SLOW} did not reach survival: {:?}",
            slow.disconnect
        ));
    }
    slow.hold_configuration(Duration::ZERO);
    pump(&mut slow, 1000, |_| false).await?;
    let lines = ask(&mut slow, &format!("pb ban {VICTIM} test")).await?;
    if denied(&lines) || !banned(&mut victim).await? {
        return Err(format!(
            "{SLOW} has no mod rank after the long login: {lines:?}"
        ));
    }
    must_run(&mut slow, &format!("pb unban {VICTIM}")).await?;
    victim.close().await;
    slow.close().await;
    Ok(())
}
