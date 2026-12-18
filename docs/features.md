[PumboProx](../README.md) · [Get started](getting-started.md) · [Commands](commands.md) · [Screenshots](screenshots.md) · [Roadmap](roadmap.md) · **Features**

---

# Features

Everything the proxy does or is going to do, each line in a sentence, sorted by where it stands.

| State | Meaning |
| --- | --- |
| **available** | in the release, 0.2.5-beta |
| **next release** | built on `main`, waits for the next release |
| **designed** | the design is written, the build has not started |
| **planned** | decided or explored, no design yet |

## Available

**Servers run from the game.** `/prox download pumpkin` fetches a Pumpkin release and checks it against its SHA256. `/prox servers new <name>` creates a server, starts it and adds it to the network. `start`, `stop`, `restart`, `logs` and `delete` do the rest, and the console takes the same commands without the slash. More in [Servers from the proxy](servers.md).

**A network with no setup.** The first start writes `pumboprox.yml`, `forwarding.secret` and `plugins/`. The console shows a one-time code, and `/prox claim <code>` makes you the operator.

**`/prox route`.** One screen shows the way into the network: domains, plugin gates, start servers and the fallback. Each has a button. A change writes one key to the config and keeps your comments.

**The Pumbox.** While no server is ready, players wait in an empty world on the proxy and move over as soon as one is. Commands work there, so an operator can create the first server from inside it.

**Servers that come back.** A crashed server is restarted after 1, 5 and 15 seconds. If the proxy itself dies, its servers keep running and the next start takes them over. `delete` moves a server's folder to a trash folder.

**Plugins in sandboxes.** A plugin is one WebAssembly file with a memory limit, a time budget and a deadline for every event. One that crashes is restarted, and until it is back its login checks refuse players. A plugin reloads while players stay online. It sees only its own config and data folders and has no sockets. Its HTTPS requests go through the proxy, to the hosts its manifest lists. The limits are in the [plugin reference](plugins.md#limits).

**Virtual worlds for plugins.** A plugin can keep a player in a world the proxy serves itself, before any server sees them. The PumboFilter and PumboAuth plugins use it for a bot check and a login.

**PumboBridge.** With this plugin on a Pumpkin server, the proxy teleports players within the world, changes game modes, reads inventories and turns its ranks into the server's permissions. Every message between them is signed. More in [PumboBridge](bridge.md).

**One plugin, two homes.** A Pumbo plugin runs on the proxy for the whole network or alone on a single Pumpkin server, with the same logic.

**Older clients translated.** Players on Minecraft 1.21 to 26.2 join 26.3 servers. The translation is part of the proxy.

**Premium and offline accounts.** The proxy checks premium accounts with Mojang. With the PumboAuth plugin, players without one can join too and log in with a password.

**A config that keeps your comments.** Commands that change it rewrite one key, an error names its line, and `reload` applies a change while players stay online. Every key is in [Configuration](configuration.md).

**Permissions.** Operators, a `permissions.yml` with server and group contexts, or the PumboPerms plugin with ranks for the whole network.

**No telemetry.**

## Built, in the next release

**A security review of the whole proxy**, with 21 fixes listed in the [changelog](../CHANGELOG.md). A server must be on a private network unless you allow it, a plugin needs your consent to change permissions, and a server can no longer send a player to an address of its choice.

**A third of the memory.** 246 MB with 1000 players, where 0.2.5-beta used 681 MB. The measurement is in [Test results](test-results.md#memory-and-cpu-under-load).

**A secret per server.** Forwarding profiles give a server its own mode and secret, and a secret changes one server at a time while players stay.

**Server versions detected.** The proxy asks each server for its version and recognises its software, so one network mixes versions without a line of config. A client that no server takes is refused before the login.

**Client versions you allow**, as releases and ranges in `versions.clients`.

**Waiting when logins fail.** Players wait in the Pumbox also when every server fails to take their login, for example while one restarts.

**`/health` and `/ready`** next to the metrics, and metrics behind a token.

**Config versions.** `pumboprox migrate-config` renames old keys, keeps your comments and leaves a backup. A key the proxy does not know gives a warning with its line and the closest known key.

## Designed

**The terminal control panel.** The console becomes a full-screen panel with the screens Overview, Players, Servers, Plugins and Events. A problem shows on every screen next to the command that fixes it, and Enter types the command for you. `@` finds one player among hundreds. Stopping a server asks first where its players go and when. `pumboprox console` opens the same panel for a proxy that runs in the background. Every screen has a command that prints the same as text, and a line mode stays for hosting panels and containers.

**Forks and temporary servers.** `prox new <name>` makes a server from a template and `prox fork <source>` copies a whole server under a new name and port: world, plugin data and config. Add `temp` to either, as in `prox new temp arena-1` or `prox fork temp survival`, and the server is temporary: it is deleted with its files when you delete it or when the proxy stops. So a copy can stay, or be forked, tried and thrown away. The source may keep running during a copy. The proxy saves its world first and says that the copy can miss the last seconds. `prox servers keep` makes a temporary server a saved one.

**Templates from a server.** A template can carry a world, and `prox servers templates save` makes one from a server you already have, with or without its world.

**`/prox doctor`.** One command runs named checks and gives the command to type for every problem it finds.

**Restarts that return players.** A stop moves players to another server and a restart returns them when the server is ready.

**Servers that sleep.** An empty server stops. A player who picks it wakes it and waits in the Pumbox with a progress bar.

**A version change with a way back.** The proxy changes a server's version, keeps a copy of the world and goes back when the new one does not start.

**New clients on old servers**, as the first step to every version from 1.20 to 26.3 in both directions.

**`root` with a confirm code.** `/prox root` takes the place of `/prox op`, and in the game it waits for a confirmation code.

**Config in TOML** and a tidier folder, with one migration from today's files.

## Planned and explored

A stable plugin API with a version policy. Plugins added and removed while the proxy runs. An HTTP API with tokens and an audit log. A setup wizard and a web panel that uses only that API. More server software from the proxy.

Further out: Bedrock players, clients older than 1.20, a server behind NAT that connects out to the proxy, a replay of what a player saw, an update of the proxy without disconnecting anyone.

The state of every item and what is open to take: [Roadmap](roadmap.md).

## Versions

| Your servers | Players who can join |
| --- | --- |
| Pumpkin 0.2.2, 0.2.1 and 0.2.0 (Minecraft 26.3) | Minecraft 1.21 to 26.3 |
| Pumpkin 0.1.0-dev (Minecraft 26.2) | Minecraft 26.2 only, for now |
| Other server software, Minecraft 1.21 and newer ([which and how](running.md#servers-behind-the-proxy)) | The server's own version, and 1.21 and newer when the server runs 26.3 |

The proxy is tested with real Pumpkin 0.2.2, 0.2.1 and 0.2.0 servers. It ships as one file of about 34 MB for Linux on x86_64 and ARM64 (also as static builds), Windows on x86_64 and ARM64, and macOS, and as a Docker image for `linux/amd64` and `linux/arm64`.

## Limits today

- **It is a beta.** The config format and the plugin API can still change.
- **Plugins written for another proxy do not load.** A PumboProx plugin is a WebAssembly component.
- **Java Edition, clients from 1.21, servers from 1.21.**
- **The proxy downloads and runs Pumpkin servers.** Other server software works behind it, but you start it yourself and list it in the config.
- **Running servers from the proxy is most complete on Linux and macOS.** On Windows a server left by a crashed proxy is not taken over.

More in [Known limits](roadmap.md#known-limits).

## Moving a network here

Your servers stay as they are. Turn on modern forwarding with the proxy's secret, list them under `servers:`, test with your own account and point players at the proxy last. Going back is the same in reverse. The table of what goes where is in [Upgrading](upgrading.md#moving-a-network-to-pumboprox).
