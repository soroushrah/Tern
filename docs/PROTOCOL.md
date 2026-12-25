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
`typed_start` (it builds Claude's arguments from a Start's `opts`), `conversations` (it serves a session's
conversation), `machine_load` (it says its load and disk), `agents2` (runs and automations: the machine's queue, its
automations and connectors), `auto2_set_on` (On / Off alone), `mcp_connectors` (0.13.0: connectors are plain MCP
servers, added from a pasted entry; "Tell me while I am away" is a webhook; an automation can start when a session
finishes), `asks_installs` (0.18.2: the destination answers `installs`: it brings the general helpers itself and sets an offered tool up only after a person's yes; a
device asks the person itself before it sends one without this word a request that could install an offered one). `big_files` (0.18.2: `big` and `big_save`).
`server_auto` (the older automations of steps) is no longer said since 0.13.0; its calls are gone.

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
| `Read` | `path` | text (5 MB at most; a larger file: the call `big`) or an error |
| `Write` | `path`, `text`, `base` (optional `text_hash` of what the writer last saw) | ok; when the file changed meanwhile an error `conflict <hash there>`, `conflict gone` or `conflict not-text` |
| `GitStatus` / `GitBranch` | `root` (`GitStatus`: optional `limit`, 0.15.0) | changed files / the branch. (0.15.0) `[path, code]` pairs from `git status -unormal`: a folder of new files is one entry ending in `/`; at most `limit` (else the machine's own "Git status limit"), then one entry `["\u0001more", "<total>"]` when there were more |
| `GitShowHead` | `root`, `path` | the file as HEAD has it |
| `Patch` | `root`, `a`, `b` | a unified diff (`a` against `b`, or HEAD against the files). (0.18.2) A very large change of one file is cut: its last `@@` line then ends in `Too large to show whole: +N −M`, the real numbers |
| `Review` | `root`, `act` (revert, reject, stage), `file`, `a`, `b`, `modified` | a sentence saying what was done |
| `PtyOpen` | `tid`, `cwd`, `cmd`, `rows`, `cols`, `task_env`, … | a terminal; its output comes as `Ev` with `sid` = `tid`, `Bytes` |
| `ProcOpen` | `tid`, `bin`, `args`, `cwd` | a program with pipes (a language server), same output; of Python's (`lsp-py-…`) also, as `Stderr`, the lines of its log that say how far it has read the project |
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

- **Sessions:** `sessions`, `sess_note` (title, project, mode, effort, role, claude_id), `sess_forget` (sid; `wt`: false when its worktree was discarded, 0.16.0), `history`,
  `transcript`, `rewind`, `slash`.
- **Files and search:** `files`, `fs` (with `op`: walk, get, put, mkdir, remove, trash, …: copying and moving files), `fs_changes`, `index`, `search_text`, `text_get`, `text_put`,
  `open_target` {target, root, near, dirs, exact, tid} (0.18.0: what a clicked path means there) → {kind: file, dir, many or none, paths, line, col},
  `page_address` {path, root} (0.18.0: an HTML file's address on that machine's own localhost),
  `json_patch` (RFC 7386 merge patch, plus `__tern_list` add/remove),
  `big` {path, op} (0.18.2, a file over 5 MB, a part at a time): `look` → {size, stamp}, `fits` → whether an editor takes it, `page` {k} → 64 KB as
  base64 with its first line's number, `line` {n} → where line n begins (null: still counted), `find` {q, a, b, back} and `all` {q, a, b, max} → matches
  between two places (`who` and `id`: a newer search of the same view stops the older one),
  `big_save` {id, at, text} … then {id, path, base, hash} (0.18.2: a large file is sent in pieces of 1 MB and written whole, with the checks of `Write`).
- **Terminals:** `term_running` {tids} (0.18.1: what still runs in the asking device's terminals there, asked before
  they close) → for each, its programs' command lines (none: an idle shell, or it ended).
- **Work with no window:** `srv_tabs`, `srv_tab_close`. Not calls (answered by the destination itself, for Claude):
  Claude's own tools tern_run, tern_terminal, tern_tasks, tern_files, tern_help and tern_sessions.
- **Teams (`server_team`):** `team_state`, `team_send`, `team_new_session` (`worktree`), `team_cancel`, `inbox_act`.
- **Completed (`now_clear`, 0.16.0):** `now_clear` {root, items, runs} clears finished rows for every device (files,
  worktrees and chats stay) and answers {kept: how many it may not clear}. A team item has `needs` and a run `alert` while
  it failed and nobody looked (`inbox_act` seen / `agents_act` seen); a listed run has `open_wt` (its worktree has work not
  merged) and `cleared`.
- **Runs (`agents2`):** `agents_list`, `agents_task`, `agents_act` (done, discard, go_on, stop; with `now_clear`: seen, clear), `agents_limits`,
  `agents_trail`, `agents_usage`, `agents_notify` (get, or `set` {url, headers, to, quiet, what}: how a person is told
  while away, a webhook since 0.13.0).
- **Automations and connectors (`agents2`):** `auto2_list` (automations, connectors, outbox, paused, hook port; 0.13.0
  also each connector's `secrets` [[name, set]], each automation's `spent` today and the person's `notify`),
  `auto2_save` {automation, person}, `auto2_set_on` {id, on}, `auto2_run` {id, card}, `auto2_delete`, `auto2_secret`,
  `auto2_folder` (list, read, write, approve), `auto2_pause` {on}, `auto2_session_done` {root, sid, title, answer,
  files} (0.13.0, the owner's device: a session of its window finished a turn), `outbox_act` {id, op}. Connectors:
  `conn_save` {connector: {name, mcp: {command, args, env} | {type, url, headers}, reads, writes}}, `conn_add` {text,
  name} (0.13.0: what a person pasted — a URL, a command, any app's JSON, a `claude mcp add` line, Codex TOML),
  `conn_try` {id} (0.13.0: its tools, `[{name, description, reads}]`), `conn_delete` {id} (0.13.0), `conn_approve` {id,
  sig}, `conn_secret_set` {id, name, value}. Variables: `vars_list`, `vars_set`, `vars_describe`, `vars_remove`.
- **Worktrees:** `wt` (create, merge, remove, pr).
- **Showing a session:** `conversation` {sid}: its messages, as `core/claude.rs` `Msg` serializes them: objects with
  `kind` = user, text, thinking, tool, error, notice, perm, ask, plan, turn or checkpoint and that kind's fields. A
  client shows each message it knows and skips a kind it does not (a newer machine may add kinds).
- **The machine's health:** `machine` (load, processors, memory, the home folder's disk and `disk_low`, sessions
  running and working; on a Tern Server also `server`, `browser` and `browser_missing`).
- **Browser on the server (0.7.1):** `browser_set` {on} (a Tern Server's owners: Playwright MCP with headless Chromium for
  every session started there; the install goes on in the background and is announced in the projects' notices).
- **The person:** `my_key` (their Claude API key, held in memory only), `my_zone` (their time zone), `usage`.
- **The machine:** `health` (Claude Code installed, version, signed in), `update`, `run_info`, `shell`, `trust`,
  `claude_setup_put` (owners), `checkpoint_create` / `checkpoint_restore` / `checkpoint_files`, `commit`,
  `db`, `dbstore`, `docker`, `tool_reply`.
- **The machine's tools for code:** `lsp_server` (which language helper a file has there), `lsp_folder` (the folder a file's helper
  starts in), `lsp_langs` (the languages of a project), `lsp_source` (the code behind a place that only names types), `go_lint`
  (golangci-lint for a saved file; a run over 15 s answers {job}, asked again with {job} until it is over), `runnable_spec` (what a ▶ in the editor runs), `dap` (the project's debug session: `op` state,
  configs, start, stop, step…), `lsp_install` {group, root} (0.8.4: sets a helper up; a machine that `asks_installs` refuses what was
  not agreed to), `installs` (0.18.2, the tools there; `do`: list, question, answer, allow, allowed (may this helper be set up now),
  general (bring the general helpers), engine, start, state, cancel, remove, off).

Each call's arguments and answer are in `host.rs` (`handle` and `call`); an unknown `f` answers an error.

## Rules for a new client

- Speak only what is here; check `caps` before using a feature.
- Keep nothing a destination owns: show its sessions, teams and automations as it reports them, and act through
  requests. A client that is closed loses nothing.
- Every action must be reachable by touch; what needs the person (a question, a permission, an Ask me step) is in
  the session's events and the project's Inbox (`team_state`).
