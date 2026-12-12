//! Permission nodes Pumpkin checks for its own commands (Pumpkin 0.2.0; the
//! same list serves 0.1.0-dev, where a node it does not know is harmless).
//!
//! One list for every Pumbo plugin that writes Pumpkin permissions: PumboPerms
//! sets them from its groups, PumboBridge from the proxy's table (it sends
//! them as its catalog). Nodes of later Pumpkin versions still work through
//! wildcards (`minecraft:command.*`) or when they appear in the data.

/// Built-in command nodes.
pub const COMMAND_NODES: &[&str] = &[
    "minecraft:command.advancement",
    "minecraft:command.attribute",
    "minecraft:command.ban",
    "minecraft:command.banip",
    "minecraft:command.banlist",
    "minecraft:command.bossbar",
    "minecraft:command.clear",
    "minecraft:command.clone",
    "minecraft:command.compute",
    "minecraft:command.damage",
    "minecraft:command.data",
    "minecraft:command.datapack",
    "minecraft:command.debug",
    "minecraft:command.defaultgamemode",
    "minecraft:command.deop",
    "minecraft:command.dialog",
    "minecraft:command.difficulty",
    "minecraft:command.effect",
    "minecraft:command.enchant",
    "minecraft:command.execute",
    "minecraft:command.experience",
    "minecraft:command.fetchprofile",
    "minecraft:command.fill",
    "minecraft:command.fillbiome",
    "minecraft:command.forceload",
    "minecraft:command.function",
    "minecraft:command.gamemode",
    "minecraft:command.gamerule",
    "minecraft:command.give",
    "minecraft:command.help",
    "minecraft:command.item",
    "minecraft:command.kick",
    "minecraft:command.kill",
    "minecraft:command.list",
    "minecraft:command.locate",
    "minecraft:command.loot",
    "minecraft:command.me",
    "minecraft:command.msg",
    "minecraft:command.op",
    "minecraft:command.pardon",
    "minecraft:command.pardonip",
    "minecraft:command.particle",
    "minecraft:command.perf",
    "minecraft:command.place",
    "minecraft:command.playsound",
    "minecraft:command.posteffect",
    "minecraft:command.raid",
    "minecraft:command.random",
    "minecraft:command.random.reset",
    "minecraft:command.recipe",
    "minecraft:command.reload",
    "minecraft:command.return",
    "minecraft:command.ride",
    "minecraft:command.rotate",
    "minecraft:command.say",
    "minecraft:command.schedule",
    "minecraft:command.scoreboard",
    "minecraft:command.seed",
    "minecraft:command.selector",
    "minecraft:command.setblock",
    "minecraft:command.setidletimeout",
    "minecraft:command.setworldspawn",
    "minecraft:command.spawnpoint",
    "minecraft:command.spectate",
    "minecraft:command.spreadplayers",
    "minecraft:command.stop",
    "minecraft:command.stopsound",
    "minecraft:command.stopwatch",
    "minecraft:command.summon",
    "minecraft:command.swing",
    "minecraft:command.tag",
    "minecraft:command.team",
    "minecraft:command.teammsg",
    "minecraft:command.teleport",
    "minecraft:command.tellraw",
    "minecraft:command.test",
    "minecraft:command.tick",
    "minecraft:command.time",
    "minecraft:command.title",
    "minecraft:command.transfer",
    "minecraft:command.trigger",
    "minecraft:command.waypoint",
    "minecraft:command.weather",
    "minecraft:command.whitelist",
    "minecraft:command.worldborder",
    "pumpkin:command.plugin",
    "pumpkin:command.plugins",
    "pumpkin:command.pumpkin",
    "pumpkin:command.tps",
];

/// Exact nodes of the Pumbo plugins in Pumpkin form, without the ones a config
/// adds (`pumbobans:limit.<group>`). PumboBridge sends them in its catalog and
/// PumboPerms on Pumpkin decides them, so a node under a wildcard Pumpkin
/// cannot read still gets its own value. Each plugin core tests its part.
pub const PUMBO_NODES: &[&str] = &[
    "pumboauth:command",
    "pumboauth:forcechangepassword",
    "pumboauth:forcelogin",
    "pumboauth:forceoffline",
    "pumboauth:forcepremium",
    "pumboauth:forceregister",
    "pumboauth:import",
    "pumboauth:info",
    "pumboauth:logout",
    "pumboauth:player",
    "pumboauth:reload",
    "pumboauth:reset2fa",
    "pumboauth:stats",
    "pumboauth:unblock",
    "pumboauth:unregister",
    "pumboauth:version",
    "pumbobans:admin.import",
    "pumbobans:admin.purge",
    "pumbobans:admin.reload",
    "pumbobans:admin.version",
    "pumbobans:alts",
    "pumbobans:ban",
    "pumbobans:banlist",
    "pumbobans:check",
    "pumbobans:command",
    "pumbobans:exempt.ban",
    "pumbobans:exempt.bypass",
    "pumbobans:exempt.kick",
    "pumbobans:exempt.mute",
    "pumbobans:exempt.warn",
    "pumbobans:history",
    "pumbobans:ipban",
    "pumbobans:ipmute",
    "pumbobans:kick",
    "pumbobans:mute",
    "pumbobans:mutelist",
    "pumbobans:notify",
    "pumbobans:notify.alts",
    "pumbobans:notify.silent",
    "pumbobans:staffhistory",
    "pumbobans:tempban",
    "pumbobans:tempmute",
    "pumbobans:unban",
    "pumbobans:unbanip",
    "pumbobans:unmute",
    "pumbobans:unwarn",
    "pumbobans:viewips",
    "pumbobans:warn",
    "pumbobans:warns",
    "pumbofilter:attack",
    "pumbofilter:bypass",
    "pumbofilter:captcha",
    "pumbofilter:command",
    "pumbofilter:reload",
    "pumbofilter:stats",
    "pumbofilter:unverify",
    "pumbofilter:verify",
    "pumbofilter:version",
    "pumboperms:command",
    "pumboperms:editor",
    "pumboperms:export",
    "pumboperms:group.create",
    "pumboperms:group.delete",
    "pumboperms:group.info",
    "pumboperms:group.list",
    "pumboperms:group.listmembers",
    "pumboperms:group.meta.info",
    "pumboperms:group.meta.set",
    "pumboperms:group.meta.unset",
    "pumboperms:group.parent.add",
    "pumboperms:group.parent.info",
    "pumboperms:group.parent.remove",
    "pumboperms:group.parent.set",
    "pumboperms:group.permission.check",
    "pumboperms:group.permission.clear",
    "pumboperms:group.permission.info",
    "pumboperms:group.permission.set",
    "pumboperms:group.permission.unset",
    "pumboperms:group.rename",
    "pumboperms:group.setdisplayname",
    "pumboperms:group.setweight",
    "pumboperms:import",
    "pumboperms:log",
    "pumboperms:log.notify",
    "pumboperms:reload",
    "pumboperms:track.create",
    "pumboperms:track.delete",
    "pumboperms:track.edit",
    "pumboperms:track.info",
    "pumboperms:track.list",
    "pumboperms:user.clear",
    "pumboperms:user.demote",
    "pumboperms:user.info",
    "pumboperms:user.meta.info",
    "pumboperms:user.meta.set",
    "pumboperms:user.meta.unset",
    "pumboperms:user.parent.add",
    "pumboperms:user.parent.info",
    "pumboperms:user.parent.remove",
    "pumboperms:user.parent.set",
    "pumboperms:user.permission.check",
    "pumboperms:user.permission.clear",
    "pumboperms:user.permission.info",
    "pumboperms:user.permission.set",
    "pumboperms:user.permission.unset",
    "pumboperms:user.promote",
    "pumboperms:version",
    "tabasco:chat.color",
    "tabasco:chat.format",
    "tabasco:chat.link",
    "tabasco:chat.mention",
    "tabasco:command",
    "tabasco:cpu",
    "tabasco:dump",
    "tabasco:export",
    "tabasco:import",
    "tabasco:pack",
    "tabasco:parse",
    "tabasco:reload",
    "tabasco:resync",
    "tabasco:toggle",
    "tabasco:toggle.others",
];

/// Nodes of the plugins published on the Pumpkin Market (2026-11-13), as each
/// plugin spells them: Pumpkin compares nodes exactly, so `GourdPerms:admin`
/// set as `gourdperms:admin` does nothing. Read from the released file of the
/// version named with each plugin; without wildcards, the nodes a config adds
/// and nodes with a space, which no Pumbo command can name. A command node
/// given without a namespace stands as Pumpkin checks it, under the plugin's
/// name. A node of a plugin that is not installed is harmless.
pub const MARKET_NODES: &[&str] = &[
    // Ace Plasmo 0.1.0
    "ace-plasmo:activation.proximity",
    "ace-plasmo:allow_freecam",
    "ace-plasmo:command.list",
    "ace-plasmo:command.reconnect",
    // Ace SRV 0.1.0
    "ace-srv:command.admin",
    "ace-srv:command.discord",
    "ace-srv:command.link",
    // AntiVPN 0.4.3
    "AntiVPN:update_lists",
    "AntiVPN:whitelisted",
    // BadPumpkin 0.0.1
    "BadPumpkin:command.badapple",
    // ChamiEssentials 0.1.1
    "chami_essentials:feed",
    "chami_essentials:fly",
    "chami_essentials:gamemode",
    "chami_essentials:heal",
    "chami_essentials:home",
    // ClearLag 0.1.3
    "ClearLag:clearlag.use",
    // ConcelareEconomy 0.2.0
    "ConcelareEconomy:command.Admin",
    "ConcelareEconomy:command.balance",
    "ConcelareEconomy:command.pay",
    // confluxmap 0.1.2
    "confluxmap-pumpkin:cfm.use",
    // Control That Speed! 0.1.1
    "ControlThatSpeed:command.speed",
    // dChat 0.1.0
    "dchat:admin",
    "dchat:color",
    "dchat:info",
    // dHolo 0.1.0
    "dholo:admin",
    "dholo:info",
    // DistantHorizonsSupportPumpkin 0.1.1
    "DistantHorizonsSupportPumpkin:command.dhs",
    // dMOTD 0.1.0
    "dmotd:admin",
    "dmotd:info",
    // dPlaceholder 0.1.0
    "dplaceholder:admin",
    "dplaceholder:use",
    // dTab 0.1.0
    "dtab:admin",
    "dtab:info",
    // DynamicLightsPumpkin 0.1.0
    "DynamicLightsPumpkin:command.dynamiclights",
    // E 1.0.0
    "e:e",
    // EconomyGolem 1.1.1
    "EconomyGolem:command.balance",
    "EconomyGolem:command.pay",
    // EpicRTP 0.1.0
    "epic-rtp:bypass-cooldown",
    "epic-rtp:reload",
    "epic-rtp:use",
    // Fly Command 1.1.4
    "fly_command:fly_command",
    // / Freeze! 0.1.0
    "slashfreeze:freeze",
    // GourdPerms 1.4.1
    "GourdPerms:admin",
    "GourdPerms:chat_formatting",
    // GourdRTP 0.3.4
    "GourdRTP:rtp",
    // headfx 0.1.0
    "headfx:command.use",
    // Jinxcore 1.1.0
    "jinxcore:admin",
    "jinxcore:anticheat",
    "jinxcore:antivpn",
    "jinxcore:chat",
    "jinxcore:help",
    "jinxcore:home",
    "jinxcore:home.delete",
    "jinxcore:home.limit.view",
    "jinxcore:home.list",
    "jinxcore:home.set",
    "jinxcore:home.use",
    "jinxcore:homes.limit.1",
    "jinxcore:homes.limit.10",
    "jinxcore:homes.limit.3",
    "jinxcore:homes.limit.5",
    "jinxcore:homes.unlimited",
    "jinxcore:moderation",
    "jinxcore:perms",
    "jinxcore:player",
    "jinxcore:spawn",
    "jinxcore:teleport",
    "jinxcore:world",
    // Kits 1.1.0
    "kits:reload",
    "kits:use",
    // landclaim-rs 0.1.5
    "landclaim:abandonclaim",
    "landclaim:admin",
    "landclaim:buyclaimblocks",
    "landclaim:claim",
    "landclaim:claimexplosions",
    "landclaim:claimlist",
    "landclaim:help",
    "landclaim:sellclaimblocks",
    "landclaim:subdivide",
    "landclaim:transferclaim",
    "landclaim:trapped",
    "landclaim:trust",
    "landclaim:trustlist",
    "landclaim:untrust",
    // Melon 0.1.0
    "melon:back.use",
    "melon:bottom.use",
    "melon:broadcast.use",
    "melon:compass.use",
    "melon:delwarp.use",
    "melon:feed.use",
    "melon:fly.use",
    "melon:flyspeed.use",
    "melon:gamemode.adventure",
    "melon:gamemode.creative",
    "melon:gamemode.spectator",
    "melon:gamemode.survival",
    "melon:gamemode.use",
    "melon:getpos.use",
    "melon:heal.use",
    "melon:help.use",
    "melon:invsee.use",
    "melon:list.use",
    "melon:more.use",
    "melon:motd.use",
    "melon:mute.use",
    "melon:ping.use",
    "melon:playtime.use",
    "melon:reload.use",
    "melon:removeall.use",
    "melon:rename.use",
    "melon:setspawn.use",
    "melon:setwarp.use",
    "melon:spawn.use",
    "melon:top.use",
    "melon:tpall.use",
    "melon:tphere.use",
    "melon:warp.use",
    // Multiversion 0.4.2
    "multiversion:update",
    // /Nightvision v0.3.0
    "slashnv:nv",
    // No Darkness 1.0.3
    "NoDarkness:command.luz",
    // ParkourPro Lite 1.1.0-Beta
    "parkourpro-lite:admin",
    "parkourpro-lite:use",
    // Pebble Aeronautics 0.3.0
    "physics:admin",
    "physics:use",
    // Perfmon 0.3.2
    "perfmon:perf",
    // Ping 1.4.0
    "PumpkinPing:command.ping",
    "PumpkinPing:command.ping.other",
    // Pisual 0.1.1
    "Pisual:admin",
    // PlasmoPumpkin 0.2.1
    "plasmo-voice:pv.mute",
    "plasmo-voice:pv.mutelist",
    "plasmo-voice:pv.unmute",
    "pv.allow_freecam",
    // Player Count 1.1.0
    "PlayerCountPlugin:playercount",
    // PLua 1.0.2
    "plua:command.plua",
    // pMultiWorld 1.0.0
    "pMultiWorld:command.create",
    "pMultiWorld:command.delete",
    "pMultiWorld:command.info",
    "pMultiWorld:command.list",
    "pMultiWorld:command.setspawn",
    "pMultiWorld:command.tp",
    // pPing 1.0.0
    "pPing:command.ping",
    "pPing:command.ping.other",
    // pSpawn 1.0.0
    "pSpawn:command.delspawn",
    "pSpawn:command.info",
    "pSpawn:command.setspawn",
    "pSpawn:command.spawn",
    "pSpawn:command.spawn.other",
    // PumpChat 1.2.0
    "pumpchat:admin",
    "pumpchat:click",
    "pumpchat:color",
    "pumpchat:command.broadcast",
    "pumpchat:command.msg",
    "pumpchat:command.rank",
    "pumpchat:command.reload",
    "pumpchat:command.reply",
    "pumpchat:decoration",
    "pumpchat:format",
    "pumpchat:gradient",
    "pumpchat:hex",
    "pumpchat:hover",
    "pumpchat:newline",
    "pumpchat:reset",
    // Pumpkin Pulse 1.0.0
    "pulse:command",
    // Pumpkin+ 0.0.5
    "pumpkinplus:command.condense",
    "pumpkinplus:command.locator",
    "pumpkinplus:command.nickname",
    "pumpkinplus:command.uncondense",
    "pumpkinplus:enderchest.use",
    "pumpkinplus:head.drop",
    "pumpkinplus:openable.knock",
    "pumpkinplus:openable.sync",
    "pumpkinplus:silence.use",
    "pumpkinplus:tameable.transfer",
    "pumpkinplus:xp.bottle",
    // PumpkinAuth 0.4.0
    "PumpkinAuth:command.auth",
    // Pumpkinetica 0.3.0
    "pumpkinetica:command.schematic",
    // PumpkinPIE 0.2.5
    "PumpkinPIE:use",
    // PumpkinStaff 0.2.1
    "PumpkinStaff:command.create",
    "PumpkinStaff:command.fly",
    "PumpkinStaff:command.freeze",
    "PumpkinStaff:command.god",
    "PumpkinStaff:command.login",
    "PumpkinStaff:command.nickname",
    "PumpkinStaff:command.remove",
    "PumpkinStaff:command.speed",
    "PumpkinStaff:command.staffchat",
    "PumpkinStaff:command.unfreeze",
    "PumpkinStaff:command.vanish",
    // PumpkinTAB 0.2.4
    "PumpkinTAB:use",
    // PumpkinVoice 1.2.0
    "pumpkin_voice:command.voicechat",
    "pumpkin_voice:groups",
    "pumpkin_voice:listen",
    "pumpkin_voice:speak",
    // PumpScripts 1.0.1
    "PumpScripts:admin",
    // PumWorld 0.0.2
    "PumWorld:admin",
    "PumWorld:tp",
    // PVault 1.0.7
    "PVault:command.balance",
    "PVault:command.balance.other",
    "PVault:command.eco",
    "PVault:command.pay",
    // PVeinminer 0.1.1
    "pveinminer:reload",
    // RedstoneReboot 1.6.7
    "RedstoneReboot:redstonereboot.use",
    // Rewardkin 1.0.0
    "rewardkin:ignoreVote",
    "rewardkin:reload",
    // RookPerms 1.0.0
    "RookPerms:command.manage",
    // RookTAB 1.0.0
    "RookTAB:command.manage",
    // rpumpkin 0.0.3
    "rpumpkin:command.book",
    "rpumpkin:command.job",
    "rpumpkin:command.rp",
    "rpumpkin:command.sheet",
    // RustPerms 1.0.3
    "RustPerms:rustperms.admin",
    // RVanish Plugin 1.0.1
    "Vanish:vanish.other",
    "Vanish:vanish.see",
    "Vanish:vanish.use",
    // Simple Homes 1.0.0
    "simple-homes:command.home",
    // SimpleHolograms 1.0
    "SimpleHolograms:admin",
    "SimpleHolograms:command",
    "SimpleHolograms:hologram.create",
    "SimpleHolograms:hologram.edit.insert_after",
    "SimpleHolograms:hologram.edit.insert_before",
    "SimpleHolograms:hologram.edit.line.add",
    "SimpleHolograms:hologram.edit.line.remove",
    "SimpleHolograms:hologram.edit.move_here",
    "SimpleHolograms:hologram.edit.move_to",
    "SimpleHolograms:hologram.info",
    "SimpleHolograms:hologram.line.set",
    "SimpleHolograms:hologram.list",
    "SimpleHolograms:hologram.remove",
    // SimpleLang 0.2.2
    "simplelang:command.lang",
    "simplelang:reload",
    // SimpleRT 1.0.0
    "SimpleRT:admin",
    // SkipNight 1.0.0
    "SkipNight:cancel",
    "SkipNight:reload",
    "SkipNight:stats",
    "SkipNight:vote",
    "SkipNight:vote.no",
    "SkipNight:vote.yes",
    // SpeedControl 1.0.0
    "SpeedControl:command.attackspeed",
    "SpeedControl:command.elytraspeed",
    "SpeedControl:command.flyspeed",
    "SpeedControl:command.miningspeed",
    "SpeedControl:command.mountspeed",
    "SpeedControl:command.reload",
    "SpeedControl:command.sneakspeed",
    "SpeedControl:command.speed",
    "SpeedControl:command.swimspeed",
    "SpeedControl:command.walkspeed",
    // Spript 0.1.1
    "Spript:spript",
    // StressBots Pumpkin 1.0.0
    "better-stressbots:use",
    // sweeperboom 0.1.0
    "sweeperboom:command.play",
    // Tabby 0.2.0
    "tabby:tabby",
    // TinyAC 3.3.13
    "tinyac:alert",
    "tinyac:command.ban",
    "tinyac:command.inspect",
    "tinyac:command.kick",
    "tinyac:command.link",
    "tinyac:command.privacy",
    "tinyac:command.report",
    "tinyac:notify.setup",
    "tinyac:notify.update",
    // TinyTPA 0.2.2
    "tinytpa:info",
    "tinytpa:tpa",
    // TPSBar 0.3+0.2.1
    "tpsbar:command.toggle",
    // two048 0.1.1
    "two048:command.play",
    // UPnPumpkin 0.1.0
    "UPnPumpkin:command.upnp",
    // vcEdit 0.3.6
    "vcEdit:command",
    "vcedit.admin",
    "vcedit.clipboard",
    "vcedit.info",
    "vcedit.reload",
    "vcedit.schem",
    "vcedit.selection",
    "vcedit.undo",
    "vcedit.wand",
    // vcGuard 0.3.6
    "vcGuard:command",
    "vcguard.admin",
    "vcguard.bypass",
    "vcguard.claim",
    "vcguard.define",
    "vcguard.flag",
    "vcguard.region",
    "vcguard.reload",
    "vcguard.remove",
    // vcPerms 0.8.5
    "vcPerms:command",
    // VEssentials 1.2.7
    "vessentials:command.afk",
    "vessentials:command.back",
    "vessentials:command.delhome",
    "vessentials:command.fly",
    "vessentials:command.flyspeed",
    "vessentials:command.home",
    "vessentials:command.listhomes",
    "vessentials:command.sethome",
    // VoteMe 0.1.0
    "voteme:admin",
    "voteme:vote",
    // Waypoints 0.1.0
    "Waypoints:command.admin",
    "Waypoints:command.use",
    // WorldEdit 0.1.0
    "WorldEdit:clipboard",
    "WorldEdit:edit",
    "WorldEdit:history",
    "WorldEdit:info",
    "WorldEdit:limit",
    "WorldEdit:selection",
    "WorldEdit:shape",
    "WorldEdit:use",
    // WorldPumpkin 0.1.0
    "WorldPumpkin:command.move",
    "WorldPumpkin:command.pos",
    "WorldPumpkin:command.redo",
    "WorldPumpkin:command.reload",
    "WorldPumpkin:command.replace",
    "WorldPumpkin:command.set",
    "WorldPumpkin:command.status",
    "WorldPumpkin:command.undo",
    "WorldPumpkin:command.walls",
    "WorldPumpkin:limit.bypass",
    "WorldPumpkin:update.notify",
    // XeItems 1.0.3
    "XeItems:ability",
    "XeItems:admin",
    "XeItems:amount",
    "XeItems:attribute",
    "XeItems:clone",
    "XeItems:command",
    "XeItems:create",
    "XeItems:delete",
    "XeItems:drop",
    "XeItems:edit",
    "XeItems:enchant",
    "XeItems:export",
    "XeItems:fromhand",
    "XeItems:give",
    "XeItems:import",
    "XeItems:info",
    "XeItems:list",
    "XeItems:lore",
    "XeItems:material",
    "XeItems:name",
    "XeItems:progress",
    "XeItems:progression",
    "XeItems:recipe",
    "XeItems:reload",
    "XeItems:set",
    "XeItems:update",
];

/// Aliases Pumpkin 0.1.0-dev and 0.2.0 run without any permission check, with
/// the node of their command and the operator level Pumpkin gives that node by
/// default: an alias of a command whose root has no executor of its own gets no
/// requirement (fixed upstream after 0.2.0, Pumpkin #3801). Without a guard
/// every player may `/tp`, `/xp`, `/banip` and `/pardonip`.
pub const UNGUARDED_ALIASES: &[(&str, &str, u8)] = &[
    ("tp", "minecraft:command.teleport", 2),
    ("xp", "minecraft:command.experience", 2),
    ("banip", "minecraft:command.banip", 3),
    ("pardonip", "minecraft:command.pardonip", 3),
];

/// The node a player needs for this command line (without `/`) when Pumpkin
/// itself does not check it ([`UNGUARDED_ALIASES`]); `None` for anything else.
/// Looks at the first word and, in `/execute`, at the word after every `run`,
/// because Pumpkin does not check the target of `execute ... run` either.
pub fn unguarded_alias(command: &str) -> Option<&'static str> {
    let mut words = command.trim_start().trim_start_matches('/').split(' ').filter(|w| !w.is_empty());
    let first = words.next()?;
    let mut candidates = vec![first];
    if first.eq_ignore_ascii_case("execute") {
        let rest: Vec<&str> = words.collect();
        candidates.extend(rest.windows(2).filter_map(|w| match w {
            [run, next] if *run == "run" => Some(*next),
            _ => None,
        }));
    }
    candidates
        .into_iter()
        .find_map(|word| UNGUARDED_ALIASES.iter().find(|(a, _, _)| word.eq_ignore_ascii_case(a)).map(|(_, n, _)| *n))
}

/// The operator level Pumpkin gives an [`UNGUARDED_ALIASES`] node by default
/// (4 for any other node).
pub fn alias_op_level(node: &str) -> u8 {
    UNGUARDED_ALIASES.iter().find(|(_, n, _)| *n == node).map_or(4, |(_, _, l)| *l)
}

/// Commands the other Pumbo plugins register on Pumpkin by default, with the
/// plugin. Pumpkin registers a second command of the same name over the first
/// without a word, so PumboPerms does not take these as short commands. Each
/// plugin core tests its part.
pub const PUMBO_COMMANDS: &[(&str, &[&str])] = &[
    (
        "PumboAuth",
        &[
            "pumboauth",
            "pa",
            "auth",
            "login",
            "l",
            "log",
            "register",
            "reg",
            "changepassword",
            "changepass",
            "cp",
            "unregister",
            "unreg",
            "logout",
            "destroysession",
            "2fa",
            "totp",
            "premium",
            "license",
        ],
    ),
    (
        "PumboBans",
        &[
            "pumbobans",
            "pb",
            "ban",
            "tempban",
            "ipban",
            "banip",
            "mute",
            "tempmute",
            "ipmute",
            "warn",
            "kick",
            "unban",
            "unbanip",
            "unmute",
            "unwarn",
            "history",
            "warns",
            "banlist",
            "mutelist",
            "checkban",
            "alts",
            "staffhistory",
        ],
    ),
    ("PumboFilter", &["pumbofilter", "pf", "captcha"]),
];

/// The Pumbo plugin that registers `command` on Pumpkin ([`PUMBO_COMMANDS`]).
pub fn pumbo_command_owner(command: &str) -> Option<&'static str> {
    PUMBO_COMMANDS.iter().find(|(_, names)| names.contains(&command)).map(|(plugin, _)| *plugin)
}

#[cfg(test)]
mod tests {
    #[test]
    fn aliases_pumpkin_leaves_open_need_their_command_node() {
        use super::unguarded_alias as u;
        assert_eq!(u("tp Steve Alex"), Some("minecraft:command.teleport"));
        assert_eq!(u("/TP 1 2 3"), Some("minecraft:command.teleport"));
        assert_eq!(u("xp add Steve 5 levels"), Some("minecraft:command.experience"));
        assert_eq!(u("banip 1.2.3.4"), Some("minecraft:command.banip"));
        assert_eq!(u("pardonip 1.2.3.4"), Some("minecraft:command.pardonip"));
        // Checked by Pumpkin itself.
        for c in ["teleport Steve", "tpa Steve", "help", "h", "?", "msg Steve tp", "", "experience add"] {
            assert_eq!(u(c), None, "{c}");
        }
        for (_, n, _) in super::UNGUARDED_ALIASES {
            assert!(super::COMMAND_NODES.contains(n), "{n}");
        }
    }

    #[test]
    fn alias_after_execute_run_is_guarded() {
        use super::unguarded_alias as u;
        assert_eq!(u("execute run tp Steve"), Some("minecraft:command.teleport"));
        assert_eq!(u("execute as @s at @s run banip 1.2.3.4"), Some("minecraft:command.banip"));
        assert_eq!(u("/execute  run execute run xp add Steve 5"), Some("minecraft:command.experience"));
        // `run` as an argument of another command is just a word.
        assert_eq!(u("msg Steve run tp"), None);
        assert_eq!(u("execute run say tp"), None);
        assert_eq!(super::alias_op_level("minecraft:command.banip"), 3);
        assert_eq!(super::alias_op_level("minecraft:command.teleport"), 2);
    }

    #[test]
    fn market_nodes_are_unique_and_fit_a_command() {
        let known = super::COMMAND_NODES.iter().chain(super::PUMBO_NODES);
        // PumboPerms keeps nodes in lower case and maps them back to these spellings.
        let mut seen: std::collections::HashSet<String> = known.map(|n| n.to_lowercase()).collect();
        for n in super::MARKET_NODES {
            let fits = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':');
            assert!(!n.is_empty() && n.bytes().all(fits) && n.matches(':').count() <= 1, "{n}");
            assert!(seen.insert(n.to_lowercase()), "{n} twice");
        }
    }

    #[test]
    fn nodes_are_unique_and_namespaced() {
        let mut seen = std::collections::HashSet::new();
        for n in super::COMMAND_NODES.iter().chain(super::PUMBO_NODES) {
            assert!(n.contains(':') && !n.contains(' ') && *n == n.to_lowercase(), "{n}");
            assert!(seen.insert(n), "{n} twice");
        }
    }
}
