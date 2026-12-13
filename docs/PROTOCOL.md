# Tern's remote protocol

How a device (Tern on a Mac now; later a tablet, a phone or another desktop) works on a destination (a Tern Server,
another Mac with Tern, a cloud machine, a codespace). The device is only a window: files, terminals, git, Claude
sessions, teams and automations live on the destination and keep going with no device connected. A new client
speaks exactly what is described here.

Source of truth: `native/src/core/remote/proto.rs` (messages), `host.rs` (the destination), `client.rs` (a device),
`auth.rs` (keys, passwords, pairing). Tests in `proto.rs` replay messages of older Terns.

## Transport

- [iroh](https://iroh.computer) QUIC, ALPN `tern/remote/1`. Each side is an Ed25519 key; its public key (64 hex
  characters) is its **ID**. Connections are end-to-end encrypted and authenticated by those keys, directly or through
  a relay (n0's by default; `tern-server relays off` for direct only).
- A device reaches a destination by ID (n0's lookup) or by an address it was given (`host:port`, from a pairing
  string).
- Framing: each message is UTF-8 JSON preceded by its length (4 bytes, big endian). At most 32 MiB; at most 16 KiB from
  a device that is not let in yet.
- The device opens one bidirectional stream for the session of messages below. Extra streams carry tunnels (pages
  loaded through the destination).

## Messages

Every message is an object with `"t"` naming its kind.

| t | Direction | Fields |
|---|---|---|
| `Hello` | device → destination | `name`, `version` (protocol, 1), `proof` (hex or null), `caps` (list), `app` (Tern's version) |
| `Challenge` | destination → device | `host` (its name), `nonce` (hex), `salt` (hex or null), `version` |
| `Waiting` | destination → device | someone there is being asked to let the device in |
| `Welcome` | destination → device | `home` (its home folder), `name`, `version` (Tern's), `caps` |
| `Denied` | destination → device | `why` (a sentence for people) |
| `Req` | device → destination | `id` (number, unique on the link), `op` (an object with `"op"`, below) |
| `Resp` | destination → device | `id`, `ok` (any JSON) or `err` (a sentence) |
| `Ev` | destination → device | `sid`, `seq`, `ev`: `{"k":"Line","v":"…"}`, `Stderr`, `Exited` (code), `Bytes` (base64) |
| `Tunnel` / `TunnelOk` / `TunnelErr` | on an extra stream | `host`, `port` / – / `why` |

A message of an unknown kind is skipped, and a `Req` with an unknown `op` gets a `Resp` with an error: both sides stay
up when the other is newer. Fields are added, never renamed; a reader ignores fields it does not know.

## Capabilities

`caps` in Hello and Welcome say what each side can do; a feature is used only when the other side has its word.
Words never change meaning. Current words: `tolerant`, `caps`, `fs_changes`, `write_base`, `host_exe`,
`auto_answers` (the destination answers Claude's database and Docker questions set to Auto), `text_files`
(text_get / text_put / json_patch), `server_team` (the destination runs teams, tasks, the Inbox and checks),
`server_auto` (it runs automations), `typed_start` (it builds Claude's arguments from a Start's `opts`),
`conversations` (it serves a session's conversation), `machine_load` (it says its load and disk).

## Letting a device in

1. The device sends `Hello` with no proof. A different protocol `version` ends with `Denied`.
2. A device already let in gets `Welcome`.
3. Otherwise the destination sends `Challenge` and waits up to 10 seconds for a second `Hello` (a device that does
   not answer is dropped):
   - a Tern Server: `salt` of its current pairing code (`tern-server pair`; 10 minutes, one device, 5 tries); no
     code: `Denied` with how to get one;
   - a Mac with a password: `salt` of the password;
   - a Mac without one: `salt` null; the device answers with `proof` null, then gets `Waiting` while its user is
     asked (Allow / Deny).
4. The second `Hello`'s `proof` is
   `hex(HMAC-SHA256(key = Argon2id(secret, salt; m=19 MiB, t=2, p=1, 32 bytes), msg = nonce + "|" + deviceID + "|" +
   destinationID))`. `salt` goes into Argon2id as the text it arrived as (its bytes, not decoded from hex); `nonce`
   and the IDs as text. A pairing code is used as printed: capitals with its two dashes (`XXXX-XXXX-XXXX`). The
   secret never travels.
5. `Welcome`, or `Denied`. Five wrong tries lock the password for 15 minutes (doubling up to 16 hours).

A pairing string is `tern-pair:<ID>:<CODE>[:<host:port>]`. On a Tern Server the first device let in is its owner;
later ones are members (`tern-server devices` lists them; `tern-server role <device> owner|member` changes one).

## Requests (`Req.op`)

| op | Fields | Answer |
|---|---|---|
| `ListDir` | `path` | the folder's entries, each `[name, path, is_dir]` |
| `Read` | `path` | text (5 MB at most) or an error |
| `Write` | `path`, `text`, `base` (optional `text_hash` of what the writer last saw) | ok; when the file changed meanwhile an error `conflict <hash there>`, `conflict gone` or `conflict not-text` |
| `GitStatus` / `GitBranch` | `root` | changed files / the branch |
| `GitShowHead` | `root`, `path` | the file as HEAD has it |
| `Patch` | `root`, `a`, `b` | a unified diff (`a` against `b`, or HEAD against the files) |
| `Review` | `root`, `act` (revert, reject, stage), `file`, `a`, `b`, `modified` | a sentence saying what was done |
| `PtyOpen` | `tid`, `cwd`, `cmd`, `rows`, `cols`, `task_env`, … | a terminal; its output comes as `Ev` with `sid` = `tid`, `Bytes` |
| `ProcOpen` | `tid`, `bin`, `args`, `cwd` | a program with pipes (a language server), same output |
| `PtyIn` / `PtyResize` | `tid`, `data` / `rows`, `cols` | ok |
| `Start` | `sid`, `cwd`, `opts` (what the session wants: `mode`, `model`, `effort`, `resume`, `fork`, `add_dirs`, `db_tools`, `chrome`, `suggest`, and what it belongs to: `project`, `title`, `role`); `args` and `model` only for machines before 0.7.0 | starts Claude Code (stream-json): `{"started": true, "epoch": n}`, or attaches to it if running: `{"attached": true, "next": seq, "epoch": n}` |
| `Send` | `sid`, `line` | a stream-json line to that Claude |
| `Stop` | `sid` | ok |
| `Attach` | `sid`, `after`, `epoch` | the session's events after `after` again; `JOIN` (2^64−1) = as it is now; another process than `epoch`: `{"restarted": true}` |
| `Call` | `f`, `args` | one of the destination's functions, below |
| `Ping` | – | `"pong"` |

Paths are the destination's own (absolute). `text_hash(t)` = `"s1:" + hex(SHA-256(t))`.

## Sessions belong to the destination

- The destination keeps every Claude session in `sessions.json` (sid, folder, title, mode, effort, model, Claude's own
  session id, its project, who started it, whose Claude account it runs on, its worktree) and keeps it running when no
  device is connected. `Call sessions {root}` lists a folder's sessions with what each is doing now.
- Each event of a session is numbered (`seq`) per Claude process (`epoch`). A device that was away sends `Attach`
  with the last `seq` it has; a gap is filled from Claude's transcript.
- What one device writes into a session reaches every other device as a line
  `{"type":"tern_echo","by":<the writing device's ID>,"line":<the JSON object it wrote>}`.
- When Claude on the destination needs something only a window can do, a line `{"type":"tern_ask","n":…,"tool":…,
  "args":…}` comes in the session's events; a device answers it with the call `tool_reply` {n, …}.

## Calls (`Req.op = Call`)

- **Sessions:** `sessions`, `sess_note` (title, project, mode, effort, role, claude_id), `sess_forget`, `history`,
  `transcript`, `rewind`, `slash`.
- **Files and search:** `files`, `fs` (with `op`: walk, get, put, mkdir, remove, trash, …: copying and moving files), `fs_changes`, `index`, `search_text`, `text_get`, `text_put`,
  `json_patch` (RFC 7386 merge patch, plus `__tern_list` add/remove).
- **Work with no window:** `srv_tabs`, `srv_tab_close`. Not calls (answered by the destination itself, for Claude):
  Claude's own tools tern_run, tern_terminal, tern_tasks, tern_files, tern_help and tern_sessions.
- **Teams (`server_team`):** `team_state`, `team_send`, `team_new_session` (`worktree`), `team_cancel`, `inbox_act`.
- **Automations (`server_auto`):** `auto_state`, `auto_save`, `auto_act` (delete, on, off, run, test, check, run_from,
  answer, stop, pause).
- **Worktrees:** `wt` (create, merge, remove, pr).
- **Showing a session:** `conversation` {sid}: its messages, as `core/claude.rs` `Msg` serializes them: objects with
  `kind` = user, text, thinking, tool, error, notice, perm, ask, plan, turn or checkpoint and that kind's fields. A
  client shows each message it knows and skips a kind it does not (a newer machine may add kinds).
- **The machine's health:** `machine` (load, processors, memory, the home folder's disk and `disk_low`, sessions
  running and working; on a Tern Server also `server`, `browser` and `browser_missing`).
- **Claude's browser (0.7.1):** `browser_set` {on} (a Tern Server's owners: Playwright MCP with headless Chromium for
  every session started there; the install goes on in the background and is announced in the projects' notices).
- **The person:** `my_key` (their Claude API key, held in memory only), `my_zone` (their time zone), `usage`.
- **The machine:** `health` (Claude Code installed, version, signed in), `update`, `run_info`, `shell`, `trust`,
  `claude_setup_put` (owners), `checkpoint_create` / `checkpoint_restore` / `checkpoint_files`, `commit`,
  `lsp_server`, `db`, `dbstore`, `docker`, `tool_reply`.

Each call's arguments and answer are in `host.rs` (`handle` and `call`); an unknown `f` answers an error.

## Rules for a new client

- Speak only what is here; check `caps` before using a feature.
- Keep nothing a destination owns: show its sessions, teams and automations as it reports them, and act through
  requests. A client that is closed loses nothing.
- Every action must be reachable by touch; what needs the person (a question, a permission, an Ask me step) is in
  the session's events and the project's Inbox (`team_state`).
