[PumboProx](../README.md) · [Get started](getting-started.md) · **Configuration** · [Servers from the proxy](servers.md) · [Running it](running.md) · [Upgrading](upgrading.md) · [Commands](commands.md) · [PumboBridge](bridge.md) · [Bridge protocol](bridge-protocol.md) · [How it works](how-it-works.md) · [Writing plugins](writing-plugins.md) · [Plugin reference](plugins.md) · [Chat look](plugin-chat.md)

---

# Configuration

Everything the proxy reads from `pumboprox.yml`. The file written on the first start holds the main sections and shows the most used other settings as comments (see [Get started](getting-started.md#the-config)); every key below has a default and can be left out.

- `pumboprox` reads `pumboprox.yml` in the directory it starts in; `pumboprox run <file>` reads another file. Relative paths in the file (secrets, `plugins/`, `servers/`, `permissions.yml`, the server icon) are read next to the config file, wherever the proxy starts. When one of them exists only in the directory the proxy starts in, or next to the config only as an empty folder (an install that worked that way before, such as `plugins/`), the proxy reads all of them from there and says so in a warning; move them next to the config.
- `pumboprox check-config [file]` checks the file and the configs of the plugins without starting the proxy, shows which client versions each server in the file takes (servers of `managed-servers` are not checked: only a running proxy knows them), and exits with 1 on an error (also when no version of `versions.clients` reaches any server). A key that nothing reads (a typo such as `max-player`) keeps the default: the start and `reload` warn about it with its line and the closest known key, and `check-config` counts it as an error.
- `reload` in the console (or `/prox reload`) reads the file again. Players stay online. The **Applies** column says what a change needs:
  - **reload**: a `reload` is enough. Settings of a login (limits, `login`, `versions`, forwarding, authentication, translation) apply to connections made after the reload. A server moved to another forwarding profile or mode is named in the log.
  - **restart**: the proxy reads it once at start; stop the proxy and start it again.

## config-version

`config-version: 2` says which version of the file layout the file follows; a file without it is version 1. When a key gets a new name, the proxy still reads the old one; a removed key it skips. Either way it warns with the line, and `pumboprox migrate-config [file]` renames or removes the key in the file: comments and layout stay, the file keeps its mode and owner, and the old file is kept as `pumboprox.yml.bak` (or `.bak.1` and up when that exists). Older versions of PumboProx do not start with a file that has `config-version: 2`; to go back to one, restore the `.bak` copy.

| Version | Change |
| --- | --- |
| 2 | `bungeecord-channel` is `messaging-channel`; the external translation provider is gone from `translation.chain` and the top level |

Times are in milliseconds unless the key says otherwise (`-secs`, `-seconds`). Texts take `&` colour codes (`&a`, `&#39FF88`) or text tags (`<green>`).

## Contents

[listener](#listener) · [status](#status) · [versions](#versions) · [login](#login) · [authentication](#authentication) · [forwarding](#forwarding) · [forwarding-profiles](#forwarding-profiles) · [servers](#servers) · [routing](#routing) · [forced-hosts](#forced-hosts) · [translation](#translation) · [storage](#storage) · [limits](#limits) · [logging](#logging) · [switching](#switching) · [commands](#commands) · [plugin-messages](#plugin-messages) · [messaging-channel](#messaging-channel) · [messages](#messages) · [virtual](#virtual) · [tab](#tab) · [pumbox](#pumbox) · [bridge](#bridge) · [managed-servers](#managed-servers) · [plugins](#plugins) · [services](#services) · [permissions](#permissions) · [placeholders](#placeholders) · [server-group](#server-group) · [style](#style)

## listener

A list: one entry per address the proxy listens on. Without any entry the proxy accepts no players.

```yaml
listener:
  - bind: "0.0.0.0:25565"
  - bind: "0.0.0.0:25566"
    proxy-protocol: true
    trusted-proxies: ["10.0.0.0/8"]
```

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `bind` | required | `ip:port` to listen on | restart |
| `transport` | `java-tcp` | Listener type; `java-tcp` (Java Edition over TCP) is the only one | restart |
| `proxy-protocol` | `false` | Read a PROXY protocol header (v1 or v2) before the handshake, for a proxy or DDoS protection in front. Needs `trusted-proxies`. `true` (or `required`): only `trusted-proxies` may connect, everyone else is refused, so nobody can bypass the protection by connecting to this address directly. `optional`: other addresses connect directly, without a header | restart |
| `trusted-proxies` | `[]` | CIDR ranges (`203.0.113.0/24`, `2001:db8::/32`) allowed to send that header. Public ranges wider than `/8` (IPv4) or `/16` (IPv6), such as `0.0.0.0/0`, are refused: anyone in them could claim any address, and IP bans and per-address limits would stop working. Private, Tailscale and `fd..` ranges may be any size | restart |
| `allow-any-proxy` | `false` | Accept such a wide range anyway | restart |

## status

What the server list shows.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `motd` | the PumboProx banner with the version | MOTD, two lines separated by `\n` | reload |
| `max-players` | `500` | The maximum shown in the server list; only shown. `limits.max-players` sets a real limit | reload |
| `version-name` | empty | Version text in the server list; empty shows `PumboProx` and the versions of `versions.clients`, for example `PumboProx 1.21.4-1.21.8, 26.3` | reload |
| `favicon` | `server-icon.png` | Server icon, a 64x64 PNG. Empty: no icon. When the default file is missing the proxy shows the Pumbo icon | reload |

## versions

The Minecraft versions players may join with. The proxy checks it when a player connects, before the login: any other version gets `unsupported-message` and never reaches the account service, the plugins or a server. The server list shows a listed version as compatible, and any other version the newest listed one. Players already online when a `reload` changes the list stay.

```yaml
versions:
  clients: ["1.21.4-1.21.8", "26.3"]
```

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `clients` | `all` | `all`, or a list of releases (`"26.3"`) and ranges (`"1.21.4-26.3"`). A release lets in every release with the same protocol: `"1.21.7"` lets in 1.21.8 too. A release this build does not know is left out with a warning (an error in `check-config`), and a range is cut to the releases it knows. Write a single release in quotes: a bare `26.3` is a number. `pumboprox version` lists the releases this build knows | reload |
| `unsupported-message` | empty | Disconnect text for any other version; `{versions}`: the listed versions. Empty: `Unsupported Minecraft version. Use <the listed versions>.`, or for a newer client `This server supports Minecraft up to <the newest listed release>.` | reload |

When the network has servers, a version none of them takes (the proxy knows the version of every server, and cannot translate the client to any of them) is refused before the login too, with `messages.no-server-for-version`. A network without servers lets every listed version into the Pumbox. The default `status.motd` names the versions of this release: set your own when you list fewer.

## login

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `online-mode` | `per-player`, with a warning at every start (the file of a new install sets `true`) | `true`: every player needs a premium account. `false`: nobody is checked. `per-player`: premium names are checked, other names join offline. With `false` or `per-player` anyone can join under any name without a password: use them only with PumboAuth and `auth` in `plugins.required-gates` | reload |
| `encrypt-offline` | `false` | Encrypt the connections of offline players too | reload |
| `prevent-proxy-connections` | `false` | Send the player's IP address with the premium check, so the session service can refuse a login from another address | reload |
| `compression-threshold` | `256` | Packets from this size in bytes are compressed between client and proxy; negative turns compression off | reload |
| `accept-transfers` | `false` | Accept clients sent here by a `transfer` from another server | reload |

## authentication

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `service` | `mojang` | Premium check; `mojang` (the Minecraft session service) is the only one | reload |
| `timeout-ms` | `5000` | How long one check may take | reload |

## forwarding

How the proxy tells a server the player's real name, UUID, skin and address.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `mode` | `modern` | `modern`: signed with a shared secret. `none`: nothing is forwarded; only for servers on the proxy's own machine (`127.0.0.1` or `::1`, or a name that resolves only there) | reload |
| `secret-file` | `forwarding.secret` | File with the secret (`modern`). A missing file is created with a random secret at start (`check-config` only says so); on Linux and macOS it must not be readable by other users (mode `0600`) | reload |
| `secret-env` | not set | Name of an environment variable holding the secret; wins over `secret-file` | reload |

Every server needs the secret of its profile. This section is the profile `default`, which a server uses unless it names another; see [`forwarding-profiles`](#forwarding-profiles) and [Your own Pumpkin servers](getting-started.md#your-own-pumpkin-servers). Servers created by the proxy get the secret of `default` on their own.

## forwarding-profiles

More ways to hand a player over, each with its own mode and secret. A server picks one with [`servers.<name>.forwarding`](#servers). The `forwarding` section is the profile `default`, and the profile `none` is built in.

```yaml
forwarding:
  mode: modern
  secret-file: forwarding.secret

forwarding-profiles:
  test:
    mode: modern          # its secret is in forwarding-test.secret
  partner:
    mode: modern
    secret-env: PARTNER_FORWARDING_SECRET

servers:
  lobby: { address: "127.0.0.1:25701" }
  staging: { address: "127.0.0.1:25702", forwarding: test }
  creative: { address: "127.0.0.1:25703", forwarding: none }
```

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `<name>.mode` | `modern` | Like `forwarding.mode` | reload |
| `<name>.secret-file` | `forwarding-<name>.secret` | Like `forwarding.secret-file`. A missing file is created with a random secret at start and on `reload`, also for a profile no server uses; `check-config` only says so (`… does not exist yet; the first start creates it`), so a typo in a profile name shows before the start | reload |
| `<name>.secret-env` | not set | Like `forwarding.secret-env` | reload |

A profile name has lower-case letters, digits and `-`, at most 32 of them. `default` and `none` are taken. `check-config` lists every profile with its mode and its servers, never a secret. Two profiles with the same secret give a warning at start, on `reload` and in `check-config`: a leak of one opens the servers of both.

A server on `none` checks nobody. It has to listen on 127.0.0.1 only. A forwarder or tunnel on 127.0.0.1 in front of a remote server defeats this rule, and the proxy cannot see it. On a machine with other users, any of them can join such a server under any name. The server sees the proxy's address and an offline UUID, so it is not for servers with PumboBridge: permissions and plugin data would not match the player.

## servers

Servers you run yourself, by name. Names that differ only in letter case are refused.

```yaml
servers:
  lobby: { address: "127.0.0.1:25566" }
  survival:
    address: "10.0.0.5:25566"
    engine: paper
    protocol: "26.3"
```

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `address` | required | `host:port`; IPv6 in brackets (`[::1]:25566`). It has to be on loopback, a private network (`10.x`, `172.16-31.x`, `192.168.x`, IPv6 `fd..`) or a tunnel (Tailscale `100.64.x`): forwarding answers are signed, not encrypted, so someone on the way could read one and join as that player. A host name (a Docker container, for example) is resolved at start and on `reload`, and every address it gives must be private; a name that does not resolve yet is only a warning | reload |
| `engine` | `auto` | The server's software: `pumpkin`, `paper`, `vanilla` or `generic`. With `auto` the proxy recognises Pumpkin, Paper and vanilla by the brand the server sends; an entry wins over what the server shows, with a warning when they differ. A fork of Paper and a server whose plugins change its brand are not recognised: give them `engine: paper`. A server the proxy cannot recognise is treated as Pumpkin, or as `generic` when its version is older than 26.2 | reload |
| `protocol` | `auto` | `auto`: the proxy asks the server for its version (see [`detection`](#detection)). A protocol number (`777`) or a release (`"26.3"`): used until the server answers something else this build knows; then the answer wins, with a warning. `any`: the server takes several client versions itself, every client joins it with its own version and the proxy never asks. Until a server with `auto` answers it is treated like `any`. With the version known the proxy can translate older clients for the server, and a client version no server takes is refused at the login | reload |
| `chat-session-forwarding` | depends on the engine: `true` for every engine today | Pass the client's chat session to the server. `false`: the server treats all chat as unsigned | reload |
| `signed-chat-cancel` | depends on the engine: `drop` on Pumpkin, `kick` on Paper, vanilla and `generic` | What happens when a plugin cancels a signed chat message on this server. `drop`: the message is dropped and the player stays. `kick`: the player is disconnected with `messages.signed-chat-blocked`. Vanilla and Paper reject every later signed message after a dropped one until the player reconnects; Pumpkin does not check | reload |
| `forwarding` | `default` | The forwarding profile for logins to this server: `default`, `none` or a name of [`forwarding-profiles`](#forwarding-profiles). A name the file does not define stops the start. A server with `engine` set must be on a profile whose mode that engine takes (vanilla: `none`); the proxy never picks the profile from the engine | reload |
| `allow-public` | `false` | Accept an `address` outside private networks anyway. Use it only when the connection is protected some other way | reload |
| `allow-transfers` | `false` | Pass the server's `transfer` packets on to the client. Without it a transfer to another server of the network becomes a normal switch and any other transfer is dropped. Such a server also uses the player's own cookies in configuration and play, which go with a transfer; a cookie it asks for while the player logs in to it comes back empty, as the client is past its own login then. Any other server gets cookies the proxy keeps for it alone during the session | reload |

Servers of [`managed-servers`](#managed-servers) join this list on their own; a server here wins over one of the proxy with the same name.

## detection

How the proxy finds out what its servers are.

```yaml
detection:
  ping: true            # ask every server for its version
```

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `ping` | `true` | Ask every server of `servers:` whose `protocol` is not `any` for its version with a status ping | reload |

The proxy opens one short status connection to every server of `servers:`: at start, after `reload` and once a minute. At start it waits up to 1 s for the first answers before it takes players, so a server that does not answer makes the start that much longer. Servers the proxy runs itself are not asked. `check-config` does not ask.

A server that limits connections per address may count these: set `ping: false`, and give every server its `protocol`.

## routing

Which server a player joins.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `selector` | `try` | How a server is picked; `try` is the only one | reload |
| `try` | `[]` | Server names in the order players try them; offline servers are tried last (see below), and a player dropped from one goes to the next | reload |

A server whose logins fail three times in a row before it answers (no connection, a timeout, the connection closed) counts as offline: players try the other servers first and it last, so a network with a single lobby still reaches it. After 5 seconds one player tries it in its place again, and each failed try doubles the wait up to a minute. One login that gets through brings it back. A kick from the server itself (a ban, a whitelist) never counts. Both changes are logged once, plugins see the server as offline, and with `metrics-bind` the gauge `pumboprox_backend_online{server="…"}` shows it. A server run by the proxy also counts as offline while it is not ready.

`/prox route` shows and edits this from the game or the console: see [The way into the network](servers.md#the-way-into-the-network).

## forced-hosts

A map from the address a player typed (lower case, without a trailing dot) to a list of servers tried instead of `routing.try`. Applies on reload.

```yaml
forced-hosts:
  "minigames.example.org": [arena, lobby]
```

## translation

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `chain` | `[multiversion, passthrough]` | Translation providers in order; the first one with a decision for a client and a server wins. `multiversion`: clients from 1.21 on a 26.3 server, inside the proxy. `passthrough`: the client and the server speak the same version | reload |
| `experimental-pairs` | `[]` | Version translation pairs marked experimental that you turn on, each written as the client's release, `>` and the server's release, in quotes: `"26.3>26.2"` is 26.3 clients on 26.2 servers. An experimental pair is off until it is listed. An entry that is not written as a pair stops the start. An entry for a release or a pair this build does not know is left out with a warning, and `check-config` fails on it; an entry for a pair that is on anyway gives a warning. `check-config` names the pairs turned on. This version has no experimental pair | reload |

A proxy built without its optional modules (`--no-default-features`) has no version translation: the default chain is `[passthrough]`, and a chain that names `multiversion` stops the start.

## storage

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `backend` | `memory` | Key-value store of the proxy; `memory` is the only one | reload |

## limits

Protection built into the proxy, before any plugin. The per-address limits count by the player's IP address (behind `proxy-protocol`, the address from the header).

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `connections-per-ip-per-second` | `3` | New connections from one address per second | reload |
| `concurrent-per-ip` | `5` | Open connections from one address | reload |
| `status-per-ip-per-second` | `10` | Server list pings from one address per second | reload |
| `max-pending-logins` | `2000` | Connections still logging in, for the whole proxy; must be more than 0 | reload |
| `max-concurrent-has-joined` | `64` | Premium checks in progress at once, for the whole proxy; must be more than 0 | reload |
| `client-packets-per-second` | `500` | Packets from one player per second | reload (new players) |
| `client-bytes-per-second` | `1048576` | Bytes from one player per second, as sent; after decompression a player may send four times this | reload (new players) |
| `command-suggestions-per-second` | `10` | Command completion requests from one player per second | reload (new players) |
| `handshake-timeout-ms` | `5000` | Time for the first packet of a connection | reload |
| `login-timeout-ms` | `30000` | Time for the whole login | reload |
| `idle-timeout-ms` | `30000` | A session with no data from the client or the server for this long is closed | reload (new players) |
| `max-players` | `0` | Players online at most; `0`: no limit. A login over it is refused with `messages.network-full`; operators and players with `pumbo.proxy.join-full` join anyway | reload |
| `max-in-gates` | `500` | Players a gate (PumboAuth, PumboFilter) holds in its login world at once; `0`: no limit. The next player who would be held is refused with `messages.gates-full`. Players who pass the gates at once do not count | reload |

## logging

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `format` | `text` | `text` or `json` (one JSON object per line) | restart |
| `level` | `info` | `error`, `warn`, `info`, `debug`, `trace` or `off`; another word stops the start (and a `reload` keeps the old config). Replies to console commands show at every level | reload |
| `filters` | empty | Levels per module over `level`, for example `pumbo_host: debug` to see the plugin host in detail | reload |
| `log-ips` | `true` | `false`: addresses in logs become a hash with a random key per run, the same address giving the same hash until a restart | restart |
| `metrics-bind` | empty (off) | `ip:port` for Prometheus metrics at `http://<ip:port>/metrics`, with `/health` and `/ready` next to them (see [Metrics and health](#metrics-and-health)). A loopback address (`127.0.0.1:9100`) unless `metrics-allow-remote` is on | restart |
| `metrics-allow-remote` | `false` | `true`: `metrics-bind` may be an address other hosts reach (`0.0.0.0:9100` in a container). Anyone who reaches the port reads player counts and server names, so set `metrics-token-file` too | restart |
| `metrics-token-file` | empty (none) | File with a token; `/metrics` then answers only requests with `Authorization: Bearer <token>`. Keep it readable only by the proxy's user (mode `0600`); a file others can read, such as a mounted secret, gives a warning. Surrounding whitespace is ignored. A file that cannot be read fails `check-config`, and at start `/metrics` answers `503` with an error in the log. `/health` and `/ready` never need it | restart |

### Metrics and health

With `metrics-bind` set, the proxy answers plain HTTP on that address, at most 64 connections at once (more are closed right away) and 5 s for each request:

| Path | Answer |
| --- | --- |
| `/metrics` (also `/`) | The series below in the Prometheus text format. With `metrics-token-file`, only for `Authorization: Bearer <token>`, otherwise `401` |
| `/health` | `200 ok` while the process runs. It answers from the first moments of the start, before plugins, managed servers (which may download a release first) and the listeners |
| `/ready` | `200 ready` once the listeners take players, every gate in `plugins.required-gates` and plugin in `plugins.required-plugins` is loaded and the proxy is not stopping; `503 not ready` otherwise, and at once when it starts stopping. A server that is down does not count: players wait in the [Pumbox](#pumbox) until it is back |

`/health` and `/ready` carry no data and never need the token. Scraping with a token:

```yaml
# prometheus.yml
scrape_configs:
  - job_name: pumboprox
    authorization:
      credentials_file: /etc/prometheus/pumboprox.token
    static_configs:
      - targets: ["127.0.0.1:9100"]
```

In a container `127.0.0.1` is the container itself, so the address has to be `0.0.0.0:9100`, with `metrics-allow-remote: true` and, unless only the host can reach the port, a token. Publish the port on the host's loopback only:

```yaml
# pumboprox.yml
logging:
  metrics-bind: "0.0.0.0:9100"
  metrics-allow-remote: true
  metrics-token-file: metrics.token   # chmod 600
```

```yaml
# compose.yml
services:
  pumboprox:
    image: ghcr.io/pumbomc/pumboprox:beta
    init: true                 # reaps the servers the proxy starts
    stop_grace_period: 60s     # see "Stopping in a container" in getting-started.md
    ports:
      - "25565:25565"
      - "127.0.0.1:9100:9100"
    volumes:
      - ./pumbo:/data
```

The image has no shell and no HTTP client, so it has no `HEALTHCHECK`; let the orchestrator ask instead. In Kubernetes, with metrics on:

```yaml
# deployment.yml (the proxy's container)
livenessProbe:
  httpGet: { path: /health, port: 9100 }
readinessProbe:
  httpGet: { path: /ready, port: 9100 }
startupProbe:   # a first start may download a server release
  httpGet: { path: /ready, port: 9100 }
  failureThreshold: 60
  periodSeconds: 5
```

Series (counters end in `_total`, the rest are gauges):

| Series | Labels | Counts |
| --- | --- | --- |
| `pumboprox_connections_total` | | Accepted connections |
| `pumboprox_connections_rejected_total` | `reason`: `pending_logins`, `ip_rate`, `ip_concurrent`, `status_rate`, `proxy_header`, `proxy_untrusted` | Connections closed by a limit or a bad PROXY header |
| `pumboprox_timeouts_total` | `phase`: `handshake`, `login`, `idle` | Connections closed by a timeout |
| `pumboprox_status_total` | `kind`: `modern`, `legacy` | Server list pings |
| `pumboprox_logins_total` | `result`: `online`, `offline`, `denied`, `auth_failed`, `auth_unavailable` | Logins |
| `pumboprox_protocol_errors_total` | | Connections closed for a malformed packet |
| `pumboprox_limit_kicks_total` | `limit`: `packets` | Players kicked for `limits.client-packets-per-second` or `client-bytes-per-second` |
| `pumboprox_dropped_packets_total` | `kind`: `command_suggestion`, `keep_alive`, `custom_payload`, `session_command`, `virtual_input` | Packets the proxy dropped: command completions over the limit, keep-alive answers to nothing the proxy sent, plugin messages from clients on the channel servers use to message the proxy, commands for a session whose queue was full, input a virtual world had no room for |
| `pumboprox_fixed_packets_total` | `kind`: `trail_particle` | Packets from a server repaired before they reach the client |
| `pumboprox_bytes_total` | `from`: `client`, `backend` | Bytes relayed |
| `pumboprox_backend_connects_total` | `result`: `ok`, `failed` | Connections to servers; every attempt counts, also the retries of players waiting in the Pumbox |
| `pumboprox_switches_total` | `result`: `ok`, `failed` | Server switches; a join or a retry from the Pumbox whose servers all failed counts as `failed` |
| `pumboprox_fallbacks_total` | | Players moved to another server after theirs closed |
| `pumboprox_reconnects_total` | | Reconnects of a player to the server they are on (a plugin asked for one) |
| `pumboprox_proxy_commands_total` | | Proxy commands run |
| `pumboprox_chat_cancelled_total` | | Chat messages a plugin cancelled |
| `pumboprox_virtual_entries_total`, `pumboprox_virtual_releases_total` | | Players who entered and left a virtual world (gates, the Pumbox) |
| `pumboprox_auth_requests_total`, `pumboprox_auth_request_microseconds_total` | | Requests to the authentication service and their total time |
| `pumboprox_transfers_total` | `result`: `blocked`, `switched` | `transfer` packets from servers, blocked without `allow-transfers` or turned into a switch |
| `pumboprox_premium_checks_total` | `result`: `cached`, `lookup`, `throttled`, `rate_limited` | Premium-name checks of `online-mode: per-player` |
| `pumboprox_translate_dropped_total` | `to`: `client`, `server`; `packet`: its name, `unknown` for an ID the tables do not have | Packets the version translator dropped (one it cannot read, or one the other version does not have). The first of each per server is logged at `debug` |
| `pumboprox_players_online` | | Players online |
| `pumboprox_pending_logins` | | Connections still logging in |
| `pumboprox_players_in_gates` | | Players held by a gate |
| `pumboprox_backend_online` | `server` | `1` unless the server is [offline](#servers) after failed logins or, run by the proxy, not ready |
| `pumbo_plugin_<plugin>_<name>` | the plugin's | Metrics plugins declare |

## switching

Moving players between servers.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `config-buffer-bytes` | `16777216` (16 MiB) | Packets of the next server held while the client leaves the old one | reload |
| `config-buffer-ms` | `10000` | How long they are held | reload |
| `resource-packs-on-switch` | `pop` | `pop`: the previous server's resource packs are removed on a switch. `keep`: they stay | reload |
| `reconnect-cooldown-ms` | `30000` | Minimum time between two reconnects of one player to the same server | reload |
| `fallback-reasons` | `["server closed", "server stopped", "restarting", "shutting down"]` | A kick whose text contains one of these (any letter case), or the vanilla shutdown message, sends the player to the next server instead of disconnecting them | reload |

## commands

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `operators` | `[]` | Player UUIDs with every `pumbo.proxy.*` permission. `/prox op`, `/prox deop` and `/prox claim` edit this list | reload |
| `sensitive` | `[]` | Command names that never reach a server, also when no plugin handles them (for example `login`); plugins add their own | reload |

## plugin-messages

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `server-brand-suffix` | `" (PumboProx)"` | Added to the server brand the client shows (F3); empty leaves it unchanged | reload |

## messaging-channel

The `bungeecord:main` plugin message channel, for older server plugins that ask the proxy for players and servers. Before `config-version: 2` this section was called `bungeecord-channel`; the old name still works with a warning, and `pumboprox migrate-config` renames it.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `enabled` | `true` | Answer messages on the channel | reload |
| `subchannels` | all eight | The subchannels answered: `Connect`, `ConnectOther`, `IP`, `UUID`, `GetServer`, `GetServers`, `PlayerCount`, `PlayerList`. Other names are refused | reload |

## messages

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `no-server` | `No server is available right now.` | No server could be reached | reload |
| `no-server-for-version` | `This network has no server for Minecraft {version}. Please join with {supported}.` | No server speaks the client's version: at the login, when the network has servers, and when a change of the server list leaves the player without one. `{version}`: the client's release, `{supported}`: the releases of the servers | reload |
| `signed-chat-blocked` | `Your message was blocked. Please reconnect.` | Kick text for `signed-chat-cancel: kick` | reload |
| `network-full` | `The network is full. Please try again later.` | Kick text when `limits.max-players` is reached | reload |
| `gates-full` | `Too many players are logging in right now. Please try again in a moment.` | Kick text when `limits.max-in-gates` is reached | reload |

## virtual

Worlds the proxy shows itself, without a server.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `gate-timeout-ms` | `120000` | Longest time the plugin gates may hold a player in a virtual world, all gates together: it starts when the player enters, while each gate's own `plugins.gate-timeout-ms` starts with that gate. Set it to at least the sum of the gates' timeouts (for example PumboFilter 30 s and PumboAuth 60 s: 90 s or more); the proxy warns at start when one gate alone is allowed longer | reload |
| `test-gate` | `false` | For tests: every player first waits in a test world of the proxy, then goes to a server. `gate <player>` in the console sends a player there | reload |
| `test-gate-seconds` | `10` | How long the test world holds a player; `0`: until the player types `/gate release` | reload |

## tab

Header and footer of the player list, rendered per player with placeholders. When set, they replace the server's.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `header` | empty | Header text; empty leaves it to the server | reload |
| `footer` | empty | Footer text; empty leaves it to the server | reload |
| `refresh-ms` | `1000` | How often placeholders in them are updated | reload |

## pumbox

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `enabled` | `true` | Players wait in an empty world of the proxy while no server can take them, and join one when it is ready. `false`: they are disconnected with `messages.no-server` | reload |

## bridge

Where the [PumboBridge](bridge.md) plugin on your Pumpkin servers connects. Unknown keys here are an error.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `enabled` | `true` | Accept bridges | restart |
| `listen` | `127.0.0.1:25578` | `ip:port` the bridges connect to: loopback, a private network or Tailscale (`100.64.x`). `0.0.0.0`, `[::]` and public addresses are refused, since bridge frames are signed, not encrypted | restart |
| `allow-public` | `false` | Accept a `listen` address on every interface or a public one anyway | restart |
| `key-file` | `bridge.key` | The bridge key (64 hex digits), created on the first start with mode `0600`. A key file other users can read is set to `0600`, or a warning names it when that is not possible (a read-only mount). `prox bridge key` in the console prints it | restart |
| `key-env` | not set | Name of an environment variable holding the key; wins over `key-file`, and the proxy stops at start when the variable is not set | restart |
| `command-timeout-ms` | `5000` | How long a command sent to a server waits for its answer | restart |
| `trusted-plugins` | `[pumbo-core]` | Plugins that may send commands to the servers; any plugin that uses the bridge may read from them | restart |
| `stats-ms` | `5000` | How often a server reports its TPS and load | restart |
| `player-stats-ms` | `2000` | How often a server reports its player data | restart |
| `test-silence-ms` | `15000` | For tests: how long a bridge may stay silent before the proxy closes it; it is pinged every third of that | restart |

## managed-servers

Servers the proxy downloads, creates and runs: see [Servers from the proxy](servers.md). Every change here needs a restart.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `enabled` | `true` | Servers from the proxy | restart |
| `dir` | `servers` | Server folders, `servers.yml`, `templates/`, `.trash/` | restart |
| `versions-dir` | `versions` | Downloads, in `versions/<software>/<tag>/` | restart |
| `ports` | `25700-25799` | Ports for new servers, on `127.0.0.1`, as `first-last` | restart |
| `download-from-game` | `true` | Allow `/prox download` from the game; the console always can | restart |
| `allow-unverified` | `false` | Accept releases without a SHA256 checksum (development builds) | restart |
| `stop-timeout-secs` | `30` | How long a server gets after `stop` before it is killed | restart |
| `templates` | one template, `default` | How new servers are made, by template name | restart |

Keys of a template:

| Key | Default | Description |
| --- | --- | --- |
| `source` | `pumpkin` | Server software |
| `version` | `latest` | `latest` (the newest downloaded release) or a release tag |
| `autostart` | `true` | Start the server right after `new` and with the proxy |
| `restart-on-crash` | `3` | Restarts after crashes within 10 minutes; after that the server stays down |

## plugins

The plugin host. Apart from `required-gates`, the plugin host reads this section once at start.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `dir` | `plugins` | Plugin files (`.wasm`), with a folder per plugin for its `config.yml` and `data/` for its data | restart |
| `required-gates` | `[]` | Gates that must be loaded and running, for example `auth`; while one is missing or disabled, logins are closed. `/prox route gates` edits it | reload |
| `required-plugins` | `[]` | The same for plugins that are not gates | restart |
| `memory-mb` | `256` | Memory limit of one plugin | restart |
| `budget-ms` | `200` | Longest stretch a plugin may run without returning to the proxy | restart |
| `load-budget-ms` | `2000` | The same while a plugin loads (also after a reload or a restart of the plugin) | restart |
| `init-timeout-ms` | `10000` | Time for a plugin to start | restart |
| `gate-timeout-ms` | `120000` | Longest time one gate may hold a player; see also `virtual.gate-timeout-ms`. A gate plugin's own time limit above two minutes (PumboAuth `auth.timeout-seconds`, PumboFilter `captcha.timeout-seconds`) needs this and `virtual.gate-timeout-ms` raised too: the proxy does not read plugin settings and does not warn about them | restart |
| `gate-timeouts` | `{}` | The same per gate name, for example `{ auth: 120000 }` | restart |
| `gate-reload-wait-ms` | `10000` | How long players at a gate wait for that gate's plugin while it reloads or restarts | restart |
| `timeouts` | `{}` | Deadline per event kind, for example `{ chat: 150 }`. Defaults: `handshake` and `status` 100, `pre-login`, `profile` and `login` 5000, `chat`, `backend-command` and `plugin-message` 200, `server-connect` and `server-kicked` 2000, `placeholder` 50, `permission-load` 2000, others 5000 | restart |
| `on-failure` | `{}` | What a failed or late plugin means per event kind: `allow` or `deny`. It can only make an event stricter than the plugin's own setting. Defaults: `deny` for `gate`, `pre-login`, `profile` and `login`, `allow` for the rest | restart |
| `http-allow-private` | `false` | Let plugins make HTTP requests to private and loopback addresses | restart |
| `allow-premium-profile-changes` | `false` | Let plugins change the name, UUID or skin of premium players | restart |
| `restart-backoff-ms` | `[1000, 5000, 30000]` | Waits before restarting a crashed plugin, one per attempt | restart |
| `max-failures` | `5` | Crashes within `failure-window-ms` after which a plugin is disabled until `/prox plugins reload` | restart |
| `failure-window-ms` | `300000` | See `max-failures` | restart |
| `mailbox` | `4096` | Events waiting per plugin | restart |
| `timers-per-plugin` | `1024` | Timers one plugin may have | restart |
| `log-lines-per-second` | `100` | Log lines one plugin may write per second | restart |
| `messages` | see below | Texts of the plugin host | restart |
| `<plugin id>` | enabled everywhere | Where a plugin is enabled and what it may do, see below | restart |

Event kinds for `timeouts` and `on-failure`: `handshake`, `status`, `pre-login`, `profile`, `login`, `gate`, `server-connect`, `server-connected`, `server-kicked`, `disconnect`, `chat`, `backend-command`, `plugin-message`, `context-changed`, `command`, `timer`, `virtual-input`, `service-call`, `service-changed`, `placeholder`, `permission-load`, `bus-event`, `admin`.

`plugins.messages` (text tags and [style](#style) tags):

| Key | Default |
| --- | --- |
| `login-unavailable` | `<err>Logging in is temporarily unavailable. Please try again in a moment.` |
| `command-unavailable` | `<err>This command is temporarily unavailable.` |
| `no-permission` | `<err>You do not have permission to use this command.` |
| `gate-failed` | `<err>Could not verify the connection. Please try again.` |
| `permissions-unavailable` | `<err>Permissions are temporarily unavailable. Please try again in a moment.` |
| `plugin-restarting` | `<err>{plugin} is restarting. Please try again in a moment.` (`{plugin}`: the plugin id) |

`plugins.<plugin id>` limits a plugin to some servers. Without `servers` and `groups` it is enabled everywhere; `except` wins over both. Unknown keys here are an error.

```yaml
plugins:
  dir: plugins
  required-gates: [auth]
  pumbo-example:
    groups: [minigames]
    except: [bedwars]
  shop:
    grants: [permissions-write]
```

| Key | Default | Description |
| --- | --- | --- |
| `servers` | `[]` | Server names |
| `groups` | `[]` | Names from [`server-group`](#server-group) |
| `except` | `[]` | Servers or groups where the plugin is off |
| `grants` | `[]` | What you allow the plugin beyond its sandbox. `permissions-write`: it may change permissions, when its manifest asks for it |

## services

How plugins call each other. Read once at start.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `max-depth` | `8` | How deep calls between plugins may nest | restart |
| `default-timeout-ms` | `1000` | Deadline of a call that sets none | restart |
| `queue-per-provider` | `1024` | Calls waiting for one providing plugin | restart |
| `in-flight-per-pair` | `64` | Calls in progress from one plugin to another | restart |
| `restart-wait-ms` | `2000` | How long a call waits for a providing plugin that is restarting | restart |
| `providers` | `{}` | Which plugin provides a service when several declare it: service name → plugin id | restart |
| `bus-queue` | `1024` | Bus events waiting per subscribing plugin | restart |

## permissions

Where permissions come from. `reload` reads the permissions file again; the keys below are read once at start.

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `provider` | `auto` | `auto`: PumboPerms (`pumbo-perms`) when it is installed, else the file; with only another permission plugin installed the proxy does not start. `file`: only the file. Or the id of a permission plugin; when that plugin is not installed, the proxy does not start. Only the plugin chosen here provides `pumbo:permissions` to other plugins | restart |
| `file` | `permissions.yml` | The permissions file, see [Commands](commands.md#permissions) | restart |
| `load-at` | `after-gates` | When a player's permissions are loaded: `after-gates` or `after-profile` | restart |
| `load-timeout-ms` | `2000` | Time for the permission plugin to load one player | restart |
| `on-load-failure` | `deny` | When the permission plugin cannot load a player: `deny` refuses the login, `file-only` lets them in with the permissions from the file | restart |
| `offline-timeout-ms` | `500` | Time for a permission check of a player who is not online | restart |
| `offline-cache-ms` | `30000` | How long such an answer is reused | restart |

## placeholders

| Key | Default | Description | Applies |
| --- | --- | --- | --- |
| `unresolved` | `keep` | A placeholder no plugin answers: `keep` shows it as written, `empty` removes it | restart |
| `pull-timeout-ms` | `50` | Time for a plugin to answer one placeholder | restart |
| `aliases` | `{}` | Short names for placeholders, for example `{ rank: pumboperms_rank }` | restart |
| `rich` | `{}` | Namespaces whose values may keep click and hover events, for example `{ pumboperms: true }` | restart |
| `cache-entries` | `10000` | Placeholder values kept in the cache | restart |

## server-group

A list of named groups of servers, for plugin scopes and permission contexts. A server may be in several groups; the first group in the file comes first. Applies after a restart.

```yaml
server-group:
  - name: minigames
    servers: [arena, bedwars]
  - name: survivals
    servers: [survival, survival2]
```

## style

The colours of the style tags (`<p>`, `<err>` and the others) in texts of plugins and of the plugin host, as text tags. Applies after a restart.

| Key | Default |
| --- | --- |
| `p` | `<aqua>` |
| `s` | `<gray>` |
| `ok` | `<green>` |
| `warn` | `<yellow>` |
| `err` | `<red>` |
| `muted` | `<dark_gray>` |
