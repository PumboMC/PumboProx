<p align="center">
  <img src="assets/readme/banner.png" alt="PumboProx: everything you need to run a network on Pumpkin" width="100%">
</p>

<p align="center">A Minecraft proxy for Pumpkin networks that also runs your servers.</p>

<p align="center">
  <a href="https://github.com/PumboMC/PumboProx/releases/latest"><img src="https://img.shields.io/github/v/release/PumboMC/PumboProx?include_prereleases&label=release&color=F28C28" alt="Latest release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPL--3.0-blue" alt="License: GPL-3.0"></a>
  <img src="https://img.shields.io/badge/built%20with-Rust-orange?logo=rust" alt="Built with Rust">
  <img src="https://img.shields.io/badge/plugins-WebAssembly-654FF0?logo=webassembly&logoColor=white" alt="WebAssembly plugins">
  <img src="https://img.shields.io/badge/Minecraft-1.21%20%E2%80%93%2026.3-62B47A" alt="Minecraft 1.21 to 26.3">
  <a href="https://github.com/Pumpkin-MC/Pumpkin"><img src="https://img.shields.io/badge/Pumpkin-0.2.2%20%7C%200.2.1%20%7C%200.2.0-F28C28" alt="Pumpkin 0.2.2, 0.2.1 and 0.2.0"></a>
  <img src="https://img.shields.io/badge/status-beta-yellow" alt="Status: beta">
  <a href="https://discord.gg/CNptMEDts"><img src="https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white" alt="Join us on Discord"></a>
</p>

> [!NOTE]
> PumboProx is in **beta** (0.2.5-beta). Try it on a test network before you put players on it.

## Why PumboProx

Every part carries its state: <img src="https://img.shields.io/badge/-available-2ea44f" alt="available"> in the release, <img src="https://img.shields.io/badge/-next%20release-1f6feb" alt="next release"> built and waiting, <img src="https://img.shields.io/badge/-designed-8957e5" alt="designed"> not built yet, <img src="https://img.shields.io/badge/-planned-6e7681" alt="planned"> further out.

### The network is run from the game

<p align="center">
  <img src="assets/readme/from-the-game.png" alt="From an empty folder to a running network in four commands. In a terminal: ./pumboprox writes the config and shows a one-time code. In the game: /prox claim makes you the operator, /prox download pumpkin fetches a Pumpkin release checked against its SHA256, /prox servers new lobby creates a server, starts it and adds it to the network." width="100%">
</p>
<p align="center">
  <img src="assets/readme/servers.png" alt="/prox servers in the game: lobby and survival, both ready, with the Pumpkin version, port, players, memory and uptime of each">
</p>

<img src="https://img.shields.io/badge/-available-2ea44f" alt="available"> No shell on the machine and no start scripts. The console takes the same commands.

### A control panel in the terminal

<p align="center">
  <img src="assets/readme/panel.png" alt="Design preview of the control panel. One screen shows the players and their client versions, the proxy's CPU and memory, four servers with players, TPS, CPU and memory, the plugins, a box named needs attention with the command that fixes the problem, and a live list of events. A problem comes with the command that fixes it, @ finds one player among hundreds, a stop asks where players go, and the panel attaches to a running proxy." width="100%">
</p>

<img src="https://img.shields.io/badge/-designed-8957e5" alt="designed"> Five screens in place of a scrolling log. The picture shows the design. The panel is not in the proxy yet.

### Copy a server, try a change, throw it away

<p align="center">
  <img src="assets/readme/servers-flow.png" alt="One command per server, new or a copy, saved or temporary. From a template: prox new arena makes a saved server, prox new temp arena-1 from bedwars a temporary one. From a server, with its world, plugin data and config: prox fork survival test makes a saved copy, prox fork temp survival a temporary copy to try an update on and throw away. A temporary server is gone when the proxy stops, and prox servers keep turns it into a saved one." width="100%">
</p>

<img src="https://img.shields.io/badge/-designed-8957e5" alt="designed"> `prox new` makes a server and `prox fork` copies one. Add `temp` to either and it is gone when the proxy stops.

### Small and fast

<p align="center">
  <img src="assets/readme/performance.png" alt="246 MB of memory with 1000 players online, 28% of one CPU core, a median of 8.8 ms to join, about 0.2 MB more per player. Memory with no players, 500 and 1000: 36, 131 and 246 MB for the build on main, 35, 352 and 681 MB for 0.2.5-beta." width="100%">
</p>

<img src="https://img.shields.io/badge/-next%20release-1f6feb" alt="next release"> One run without plugins, with players standing still: [how it was measured](docs/test-results.md#memory-and-cpu-under-load). We publish only our own numbers. `tools/bench.sh` repeats the test on your machine, next to the proxy you run today.

## All of it, by state

<p align="center">
  <img src="assets/readme/capabilities.png" alt="Available in 0.2.5-beta: servers run from the game, /prox route, the Pumbox, crashed servers restart, plugins in sandboxes, virtual worlds for plugins, PumboBridge inside servers, older clients translated, a config that keeps your comments, no telemetry. Built for the next release: a security review with 21 fixes, a third of the memory, a secret per server, server versions detected, client versions you allow, waiting when logins fail, /health and /ready, config versions. Designed: the terminal control panel, forks and temporary servers, templates from a server, /prox doctor, restarts that return players, servers that sleep, a version change with a way back, new clients on old servers, root with a confirm code, config in TOML. Planned: a stable plugin API, plugins added live, an HTTP API with tokens, a setup wizard and a web panel, more server software, Bedrock players, clients older than 1.20, a server behind NAT, a replay of a player's view, updates without disconnects." width="100%">
</p>

Every line as a sentence: [Features](docs/features.md). What is open for you to take: [Roadmap](docs/roadmap.md).

## Quick start

```sh
./pumboprox                    # in an empty folder
```

```
/prox claim <code>             # the code is in the console
/prox download pumpkin         # the list of releases
/prox download pumpkin #<n>    # the newest line that says release
/prox servers new lobby
```

Files for Linux, Windows and macOS are in [Releases](https://github.com/PumboMC/PumboProx/releases/latest). Docker, the config and your own servers: [Get started](docs/getting-started.md). Before you move a network here, read [what it cannot do yet](docs/features.md#limits-today).

## Plugins

<p align="center">
  <img src="assets/readme/join.png" alt="Two plugin screens. PumboFilter: Don't move, the bot check is running. PumboAuth: Welcome, the player is asked to register.">
</p>

Accounts, bot checks, bans and ranks are plugins on the proxy, once for every server: [PumboPerms](https://github.com/PumboMC/PumboPerms), [PumboAuth](https://github.com/PumboMC/PumboAuth), [PumboBans](https://github.com/PumboMC/PumboBans), [PumboFilter](https://github.com/PumboMC/PumboFilter) and [PumboBridge](https://github.com/PumboMC/PumboBridge). Each is a WebAssembly file in a sandbox.

<details>
<summary>All Pumbo plugins and their state</summary>
<br>

| Plugin | What it does | Status |
| --- | --- | --- |
| [**PumboPerms**](https://github.com/PumboMC/PumboPerms) | Ranks, groups and permissions for the whole network | ![stable](https://img.shields.io/badge/-stable-brightgreen) |
| [**PumboAuth**](https://github.com/PumboMC/PumboAuth) | One account for the whole network, passwords, 2FA | ![beta](https://img.shields.io/badge/-beta-orange) |
| [**PumboBans**](https://github.com/PumboMC/PumboBans) | Bans, mutes and warnings across all servers | ![beta](https://img.shields.io/badge/-beta-orange) |
| [**PumboFilter**](https://github.com/PumboMC/PumboFilter) | Anti-bot checks in a virtual world | ![beta](https://img.shields.io/badge/-beta-orange) |
| [**PumboBridge**](https://github.com/PumboMC/PumboBridge) | Lets the proxy act inside each Pumpkin server | ![beta](https://img.shields.io/badge/-beta-orange) |
| **TabascoUI** | Player list, name tags, scoreboard, action bar and chat | ![coming soon](https://img.shields.io/badge/-coming%20soon-lightgrey) |
| **PumboPHAPI** | Placeholders on a standalone Pumpkin server | ![coming soon](https://img.shields.io/badge/-coming%20soon-lightgrey) |
| **PumboPM** | Installs and updates plugins from the proxy | ![coming soon](https://img.shields.io/badge/-coming%20soon-lightgrey) |
| **PumboDB** | One SQL database for all Pumbo plugins | ![coming soon](https://img.shields.io/badge/-coming%20soon-lightgrey) |
| **PumboCore** | `/home`, `/spawn`, `/tp` and more | ![coming soon](https://img.shields.io/badge/-coming%20soon-lightgrey) |
| **PumboGuard** | Region protection, managed from the proxy | ![coming soon](https://img.shields.io/badge/-coming%20soon-lightgrey) |

</details>

## Project Pages

<table>
<tr>
<th width="33%">Run a network</th>
<th width="33%">Look closer</th>
<th width="33%">Build on it</th>
</tr>
<tr>
<td valign="top">
<a href="docs/getting-started.md">Get started</a><br>
<a href="docs/configuration.md">Configuration</a><br>
<a href="docs/commands.md">Commands</a><br>
<a href="docs/servers.md">Servers from the proxy</a><br>
<a href="docs/running.md">Running it</a><br>
<a href="docs/upgrading.md">Upgrading</a>
</td>
<td valign="top">
<a href="docs/features.md">Features</a><br>
<a href="docs/how-it-works.md">How it works</a><br>
<a href="docs/test-results.md">Performance</a><br>
<a href="docs/screenshots.md">Screenshots</a><br>
<a href="docs/roadmap.md">Roadmap</a><br>
<a href="CHANGELOG.md">Changelog</a>
</td>
<td valign="top">
<a href="docs/writing-plugins.md">For plugin developers</a><br>
<a href="docs/plugins.md">Plugin reference</a><br>
<a href="docs/bridge.md">PumboBridge</a> and its <a href="docs/bridge-protocol.md">protocol</a><br>
<a href="CONTRIBUTING.md">Contributing</a><br>
<a href="https://github.com/PumboMC/PumboProx/issues">Bug reports</a><br>
<a href="SECURITY.md">Security</a>
</td>
</tr>
</table>

## License

PumboProx is licensed under the [GNU General Public License v3.0](LICENSE). The plugin SDK, the WIT interface and the shared libraries for plugins are dual-licensed under MIT and Apache-2.0, so a plugin can use any license.

Code ported into the version translation is named in [NOTICE](crates/pumbo-translate-mv/NOTICE). Windows files are not signed yet. The [code signing policy](docs/code-signing.md) says how they will be.

PumboProx is not affiliated with Mojang, Microsoft or the Pumpkin project.
