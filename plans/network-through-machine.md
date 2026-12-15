# Network through a machine (plan, 2026-12-15)

## The idea

Today a project is either **local** (everything on this computer) or **remote** (everything on another machine, this
device only shows it). A third way: the work stays **here** (editor, builds, Claude Code and its tools, language
servers), only the project's **connections** leave through a Tern machine the user picks, like a per-project VPN.

Why people want it: the database or internal site is only reachable from the office server; the company requires
Claude's traffic to leave through its network; the laptop is strong enough, only the network is in the wrong place.

What goes through the machine (each its own switch, all in one place):

| Connection | Through the machine | Stays here |
|---|---|---|
| Claude's chat with Anthropic (Stream and CLI engines) | yes | Claude Code itself, Bash, file edits |
| Databases of the project | yes | the DB view, queries |
| Web panel pages of the project | yes | the page view |
| Commands in the project's terminals / Claude's Bash (curl, npm…) | optional | the commands run here |

## What exists already (reused, not rebuilt)

- `core/remote/socks.rs`: a proxy on 127.0.0.1 per machine, HTTP CONNECT + SOCKS5 on one port; every connection
  becomes a stream over Tern's encrypted iroh link and comes out on the other machine (the web panel of remote
  projects uses it). Names are looked up there.
- `host.rs` `tunnel_in`: the machine's side (connect to host:port on its network, pass bytes both ways).
- `client.rs` `tunnel(host, port)`: one stream to an address as the machine reaches it.
- `src-tauri/src/tap.rs`: the CLI engine's live-streaming proxy (`HTTPS_PROXY` for its Claude); today it connects to
  api.anthropic.com directly.
- Database connections through SSH (`core/db/tunnel.rs`).

## Design

**One setting per project**: Project settings → Network: "This computer" (default) / "Through <machine>", with the
switches above (Claude and databases on by default, commands off). Shown as a chip in the project's title bar
("Network: Office server"), so it is never a surprise.

1. **Claude's traffic.** Stream engine: Tern starts its `claude` with `HTTPS_PROXY=http://127.0.0.1:<socks port>`
   (Claude Code's documented corporate-proxy support). CLI engine: `tap.rs` keeps working as it does; its upstream
   connection goes through the same proxy (CONNECT) instead of straight out, so live streaming keeps working.
   TLS stays end to end between Claude Code and Anthropic: the machine passes bytes, it cannot read them.
2. **Commands (optional).** Claude's Bash and the project's terminals inherit the proxy only when "Commands" is on.
   Off: Tern keeps them direct (to verify: Claude Code's shell prefix setting, or the proxy variables unset for its
   Bash; standard solution first, no home-made workaround).
3. **Databases.** A connection marked "through <machine>": Tern opens it with `client.tunnel(host, port)` behind a
   local port (as the SSH tunnel does), so every engine (MySQL, PostgreSQL, Oracle…) works unchanged.
4. **Web panel.** A local project's pages load through the machine's proxy, as remote projects' pages already do.
5. **The machine decides who may use its network.** On the machine: "Let devices use this machine's network": owners
   yes, members asked once (as with other access); a list of what is connected now (who, to where). Off by default
   for members.
6. **When the machine is offline:** the project says so plainly ("Office server is offline: Claude and databases of
   this project wait for it") and waits. No silent fallback to the direct network (a company may require the
   path); a button "Use this computer's network for now" for when the user decides it.

## Limits (said in the manual, not hidden)

- Not a way around where Claude is offered: routing Claude through another country to use it where Anthropic does
  not serve it breaks Anthropic's terms (accounts get closed). Tern does not offer or advertise that use.
- Not account sharing: each person uses their own Claude login (or their company's API key and gateway).
- Only TCP (web, APIs, databases, Claude); no UDP, no whole-system VPN.
- Speed: a direct iroh connection adds little; through the relay (no direct path) chat still streams, big database
  results are slower.

## Phases (one release each, tests light locally and full in CI)

1. **0.9.6: Claude through a machine.** The project setting and chip; Stream and CLI engines through the machine;
   offline message; the machine's "Let devices use this machine's network". Test: two Terns linked in a test (the
   existing pair()), a stand-in Anthropic server on the machine's side only: a chat turn reaches it through the
   link; with the machine offline the project says so. Checked on Linux too (the server side).
2. **0.9.7: Databases through a machine.** Per connection "through <machine>"; DB view and Claude's db tools unchanged.
   Test: a database reachable only on the machine's side.
3. **0.9.8: Web panel and commands.** Pages of local projects through the machine; the optional "Commands" switch
   (terminals and Claude's Bash). The manual, the regressions list.

## Open questions for the owner

1. Default for "Commands": off (only Claude, databases, pages) as proposed?
2. Offline: wait with a clear message (proposed), or fall back to the direct network by itself?
3. Members on a shared machine: may use its network only after the owner allows it (proposed)?
