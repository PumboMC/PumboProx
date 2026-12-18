[PumboProx](../README.md) · [Get started](getting-started.md) · [Commands](commands.md) · [Screenshots](screenshots.md) · [Features](features.md) · **Roadmap**

---

# Roadmap

What is released, what is built, what is designed and what is only planned, with the work that is open for anyone to take. Changes of each release are in the [changelog](../CHANGELOG.md).

| State | Meaning |
| --- | --- |
| **released** | in a release you can download |
| **built** | on `main`, waits for the next release |
| **designed** | the design is written and reviewed, the build has not started |
| **planned** | decided, no design yet |
| **exploring** | a direction we want, with open questions before any decision |

> The next release will bring a major refactor, bug fixes, security hardening, and safety improvements. It will also mark a return to alpha - beta was announced too early, and I'm sorry for rushing it. The configuration format, plugin API, and internal architecture may still change.

## Where help is wanted

To take an item, [open an issue](https://github.com/PumboMC/PumboProx/issues) that names it, or say so on [Discord](https://discord.gg/CNptMEDts), so two people do not build the same thing. [CONTRIBUTING.md](../CONTRIBUTING.md) has the build, the tests and a test network on your machine in one command.

### Small changes to start with

| What | Where |
| --- | --- |
| `prox download pumpkin 0.2.2` and `prox download pumpkin latest`. Today only the full tag (`0.2.2+26.3-26.60`) or a number from the list works, and the answer is "pumpkin has no release 0.2.2" | `crates/pumbo-servers/src/versions.rs` |
| Releases before development builds in the list of `prox download pumpkin`. Development builds have no checksum, are refused, and stand first | `crates/pumbo-servers/src/versions.rs` |
| The console hint for an empty server list says `prox server new <name>`. The command is `prox servers new` | `crates/pumbo-prox/src/servers/view.rs` |
| The start message for a new bridge key says "show it with `bridge key`". The command is `prox bridge key` | `crates/pumbo-prox/src/bridge/mod.rs` |
| Raise the limit of open files to the hard limit at start, and say so in the log. With a soft limit of 1024 the proxy stops taking players near 500 | `crates/pumbo-prox/src/main.rs` |
| A server created while the bridge was off gets no bridge key when the bridge is turned on later, so its PumboBridge stays idle. Write the bridge config when a managed server starts | `crates/pumbo-servers`, `crates/pumbo-engines/src/pumpkin` |

### Reports to reproduce

| What | What we know |
| --- | --- |
| `/pumbo` typed in the game by an operator answers "You do not have permission to use this command" | seen on a development build; in the console it works, and `/prox plugins` works in the game |
| A Minecraft 26.1.2 client fails when it joins | reported once, not reproduced |
| A player without a premium account cannot chat on a server the proxy created | the proxy warns that the server enforces secure chat; not checked with a real client |

### Pieces to own

| What | State | Notes |
| --- | --- | --- |
| Servers from the proxy on Windows: memory of a server, taking over servers after the proxy crashed, stopping | planned | `crates/pumbo-servers/src/runtime.rs` has the Unix code and stubs for other systems |
| Tab completion for every argument of a plugin command (durations, group names, servers) | planned | the optional `suggest` export is in the interface; the plugins and the SDK need helpers, and the console needs a way to ask without a player |
| Templates for hosting panels | planned | a config that starts PumboProx in a panel, with the line mode of the console |
| A plugin template repository and a tutorial, the SDK on crates.io | planned | `plugins/example` is the starting point |
| More fuzz targets and protocol tests | open | `fuzz/` has nine targets; version translation has the most room |
| Measurements on other machines | open | `tools/bench.sh` adds a row to [Test results](test-results.md); Windows and ARM are not measured |

If you tried PumboProx and stopped, tell us what was missing. That is the most useful report this project can get today.

## The proxy

### Released

| What | Release |
| --- | --- |
| The proxy core: forwarding, server switching, premium and offline logins | 0.1.0-beta.1 |
| The plugin host (PumboAPI) and virtual worlds (PumboVir) | 0.1.0-beta.1 |
| Version translation: 1.21 to 26.2 clients on 26.3 servers | 0.1.0-beta.1 |
| Files for Linux, macOS and Windows, a Docker image | 0.1.0-beta.1 |
| Servers from the proxy: download Pumpkin, create, start and stop servers from the game (thanks to [@Uncover-F](https://github.com/Uncover-F) for the great idea) | 0.2.0-beta |
| `/prox route`: domains, plugin gates, start servers and the fallback, changed from the game | 0.2.0-beta |
| Run and play: the Pumbox, `/prox claim`, a config written on the first start | 0.2.5-beta |

### Built, in the next release

| What |
| --- |
| A security review of the whole proxy: 21 fixes, listed under Security in the [changelog](../CHANGELOG.md) |
| Memory: 246 MB with 1000 players, where 0.2.5-beta used 681 MB ([Test results](test-results.md#memory-and-cpu-under-load)) |
| `versions.clients`: the client versions players may join with |
| Forwarding profiles: a mode and a secret per server |
| Server detection: the proxy asks every server for its version and recognises its software |
| A server that fails its logins counts as offline and is tried last; players wait in the Pumbox when every server fails |
| `/health` and `/ready`, metrics behind a token, `limits.max-players`, `limits.max-in-gates` |
| `config-version` and `pumboprox migrate-config`; unknown keys give a warning with the line |
| Version translation as an optional module; a version's tables load on first use |
| New guides: Configuration, Running it, Upgrading, the plugin reference, the bridge protocol |

### Designed

The design of each item is written. What is left open is in the last column; an issue is the place to discuss it.

| What | In short | Open |
| --- | --- | --- |
| **The control panel** | A full-screen console with the screens Overview, Players, Servers, Plugins and Events. A problem shows on every screen with the command that fixes it. `@` finds a player. `pumboprox console` opens the same panel for a proxy that runs in the background. A line mode stays for hosting panels and containers | whether the panel takes the mouse; the limits that put a server under "needs attention" |
| **`prox new [temp]`, `prox fork [temp]`** | `prox new` makes a server from a template, `prox fork` copies a whole server under a new name and port. `temp` goes with both and makes the server temporary: it is deleted when the proxy stops, so `prox fork temp survival` is a copy to try and throw away. `prox servers keep` makes a temporary server a saved one, `prox servers cancel` stops a copy | whether a fork is saved or temporary by default; whether a temporary server is removed some minutes after its last player leaves |
| **Templates** | A template with a world, a list of templates, `prox servers templates save <server> <template> [no-world]` | whether a template's settings live in the config or in a file inside its folder |
| **`/prox root` and `/prox unroot`** | The name for an operator of the proxy, so it is not taken for an operator of a server. In the game the command waits for a code from `/prox confirm` | how long `/prox op` keeps working; whether the last root can be removed from the game |
| **`/prox doctor`** | Named checks (versions, plugin grants, the forwarding secret, the limit of open files), each with the command to type | whether it logs in with a test profile to check a forwarding secret |
| **Restart with players coming back** | A stop moves players to another server instead of kicking them; a restart returns them when the server is ready | how long a player waits before the proxy gives up |
| **Servers that sleep** | An empty managed server stops; a player who picks it wakes it and waits in the Pumbox with a progress bar | who may wake a server; the idle time before one sleeps |
| **Changing a server's version** | A new version for an existing server with a copy of the world, and the way back when it does not start. Later a share of players on the new version first | whether a change without a copy of the world is allowed |
| **Config in TOML, a tidier folder** | `pumboprox.toml` with the settings most networks touch, messages in `lang/`, `plugins/<id>/`, `servers/`, `templates/`, `logs/`, `secrets/`, `state/`. One migration from today's files | which settings stand in the short file |
| **Bridge 1.1** | The bridge tells the proxy the server's software and version, and the other half goes into PumboBridge | |
| **Newer clients on older servers** | 26.3 clients on 26.2 servers first, then every pair from 1.20 to 26.3 in both directions | how the full set of pairs is built |

### Planned

| What |
| --- |
| A stable plugin API with a version policy and a test with older plugin files |
| Plugins added and removed while the proxy runs |
| Network abilities for plugins: HTTP per plugin, HTTP routes, a TCP listener, each behind the owner's consent |
| An HTTP API for panels and hosting, with tokens, scopes, an audit log and live events |
| A setup wizard in the console; modules you install, turn on and off, checked by signature |
| A web panel built into the proxy, using only the public API |
| More server software from the proxy: download it and run it like Pumpkin (`/prox download paper` answers "coming soon" today) |
| Signed Windows files; an update of the proxy from its own command |

### Exploring

| What |
| --- |
| Bedrock players through the proxy |
| Clients older than 1.20, in our own translator |
| A server behind NAT: the server connects out to the proxy and the game traffic uses that connection |
| A replay of what a player saw, and watching a player from the game |
| An update of the proxy without disconnecting players |
| More than one proxy for a network, without an external database |
| Plugins in other languages, built against the same interface |

## The plugins

Each plugin has its own repository and changelog. This is the short view.

| Plugin | State | Next |
| --- | --- | --- |
| [PumboPerms](https://github.com/PumboMC/PumboPerms) | stable (1.0.2) | 1.1.0 is built and waits for its release: limits for staff, ranks as placeholders for other plugins, less memory per change |
| [PumboAuth](https://github.com/PumboMC/PumboAuth), [PumboBridge](https://github.com/PumboMC/PumboBridge), [PumboBans](https://github.com/PumboMC/PumboBans), [PumboFilter](https://github.com/PumboMC/PumboFilter) | beta | a review to production state, in this order, the way PumboPerms 1.0.0 was done; messages and command aliases in files; one look for chat output |
| TabascoUI | built, waits for its first release | the part that runs on the proxy |
| PumboPHAPI, PumboPM, PumboDB, PumboCore, PumboGuard | planned | |

Two things depend on Pumpkin. Tab completion of names in plugin commands comes back when a Pumpkin release no longer crashes on completions from a plugin. Every Pumbo plugin for Pumpkin gets a new build when a Pumpkin release loads plugins built for its next plugin API.

## Known limits

> [!WARNING]
> **Pumpkin 0.2.0 lets every player use `/tp`, `/xp`, `/banip` and `/pardonip`.** In the official 0.2.0 release (and in 0.1.0-dev) these aliases skip the permission check of the command they stand for, so on a plain server anyone can teleport, give experience and ban IP addresses. Pumpkin fixed it after 0.2.0 ([#3801](https://github.com/Pumpkin-MC/Pumpkin/pull/3801)). PumboBridge and PumboPerms block the four aliases on the server for players without the permission. If you run neither of them, update Pumpkin to a build with the fix.

- **Tab completion for plugin commands is partial.** For a plugin command the proxy suggests the plugin's subcommands and then the names of online players. Suggestions for every argument (durations, group names, servers) come once plugins can answer completions themselves.
- A server on the older Pumpkin 0.1.0-dev (Minecraft 26.2) accepts only 26.2 players for now; every version will be able to join it once the translation works in both directions.
- **TabascoUI is built and waits for its first release. PumboPHAPI, PumboPM, PumboDB, PumboCore and PumboGuard are planned.** None of them is part of this release. PumboDB will be one shared SQL database (SQLite, MySQL, MariaDB, PostgreSQL) for all Pumbo plugins.
- `/prox download paper` answers "coming soon".
