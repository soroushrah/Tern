# Debugging

Tern debugs programs the way VS Code and JetBrains IDEs do, with the same Debug Adapter Protocol debuggers: breakpoints in the editor's gutter, a Debug panel with the call stack, variables, watches, breakpoints and a Debug Console, and the usual keys.

## Languages and their debuggers

| Language | Debugger | Set up |
|---|---|---|
| Node / JavaScript / TypeScript | js-debug (Microsoft's debugger of VS Code, its standalone release) | downloaded on first use (about 1.3 MB, checked against its SHA-256); needs Node |
| Python | debugpy | installed with pip on first use into a virtualenv of Tern's, made with the project's Python (Settings → Runtimes) |
| PHP | PHP Debug (Xdebug's adapter of VS Code) | downloaded on first use (about 2 MB); needs Node, and Xdebug in the project's PHP |
| Go | Delve (`dlv dap`) | your own `dlv` if it is on PATH; else Tern asks first, then runs `go install github.com/go-delve/delve/cmd/dlv@latest` into its own folder |
| Rust / C / C++ / Objective-C / Swift | LLDB (`lldb-dap`) | on a Mac it comes with Apple's developer tools (Xcode or the Command Line Tools; Tern never opens their install dialog: it says to run `xcode-select --install`). On a Linux server `lldb-dap` or `lldb-vscode` from PATH, else Tern asks first and downloads CodeLLDB (about 50 MB) |
| Java | not yet | run the app with Run tasks → "Run with the debugger on port 5005" and attach IntelliJ or VS Code to it |

Debuggers live in `~/.tern/debuggers` on the machine that has the project (never system-wide, never with sudo). A download is checked against its SHA-256 and only counts once it is unpacked completely. A big set-up (Delve, CodeLLDB) asks first in the Debug panel: **Set Up** or **Not Now**.

PHP: Tern checks that the project's PHP has Xdebug (`php -m`). When it does not, it says how to add it (`pecl install xdebug`, then `zend_extension=xdebug` and `xdebug.mode=debug` in the php.ini that `php --ini` names). Tern never changes php.ini itself.

## Starting

- **Start Debugging / Continue**: the ▶ button of the Debug panel, Run → Start Debugging / Continue, F5 (VS Code and Zed keys) or ⌃D (JetBrains keys, Tern classic). It starts the configuration picked in the panel's list (the button at the left of its toolbar), else the last one started, else the first one for the open file. While paused it continues.
- Unsaved files are saved first.
- (0.9.1) From the gutter: "Debug '<name>'" in the menu of a ▶ beside a Go, Rust or Python test or program debugs just
  that one (topic editor, "Run from the gutter"); the Debug panel opens.
- The configuration list has the project's `.vscode/launch.json` configurations first (read as VS Code reads them: comments and trailing commas are fine; `${workspaceFolder}`, `${file}`, `${fileBasename}`, `${fileBasenameNoExtension}`, `${fileDirname}`, `${fileExtname}`, `${relativeFile}`, `${relativeFileDirname}`, `${workspaceFolderBasename}`, `${lineNumber}`, `${selectedText}`, `${userHome}`, `${env:NAME}` are filled in; `${command:…}` and `${input:…}` are VS Code's own and are said instead of guessed), then the ones Tern makes for the project by itself (marked "Tern"):
  - Node: the current file, package.json's `main`, and its scripts (`npm` / `pnpm` / `yarn` / `bun` `run <script>`, dev / start / serve / test first)
  - Python: the current file, pytest on the current test file, pytest for all tests, each package with a `__main__.py` as a module, Django's `manage.py runserver`
  - PHP: "PHP: Listen for Xdebug" (port 9003), "PHP: current script", and for Laravel "Laravel: php artisan serve" (with Xdebug turned on for it)
  - Go: the package of the current file, its tests, the main package
  - Rust: each binary of Cargo.toml (`cargo build --bin <name>`; cargo's JSON output says where the program is) and `cargo test`
  - C / C++ / Objective-C: "C/C++: build and debug current file" (built with `cc -g -O0` / `c++`)
  - Swift packages: `swift build` of each executable product
- Tern's own configurations are saved nowhere. **Add Configuration…** (in the list, the Run menu or Find Action) writes the picked one into `.vscode/launch.json` (made if missing) and opens it, so you can change it; VS Code reads the same file.
- launch.json's `type`s Tern knows: `node` / `pwa-node` / `chrome` / `pwa-chrome` / `msedge` (js-debug), `python` / `debugpy`, `php`, `go`, `lldb` / `lldb-dap` / `codelldb` / `cppdbg` / `rust` / `swift` (LLDB; CodeLLDB's `cargo` key works). `"debugServer": <port>` reaches a debugger already listening. Tern's own keys: `"ternBuild": [command, args…]` runs first (its output in the Debug Console), `"ternAdapter": {"command": [program, args…]}` runs another DAP debugger.
- **Restart Debugging** (↻, ⇧⌘F5 / ⌃⌥R) stops and starts it again; **Stop Debugging** (■, ⇧F5, ⌘F2) ends the program.

## The Debug panel

Shown at the bottom (the bug button on the left rail, Run → Debug Panel, ⇧⌘D with VS Code keys, ⌘5 with JetBrains keys); it opens by itself when a session starts. Drag its top edge to resize it; × hides it.

- **Toolbar**: the configuration list, then Start / Continue (▶) or Pause, **Step Over**, **Step Into**, **Step Out**, Restart, Stop, and where it is ("Paused on breakpoint · app.py:12", "Running", "Ended (exit code 0)"). Every button works by tap.
- **Debugger** tab, three columns:
  - **Threads & Call Stack**: every thread; the paused one shows its frames. Tap a thread or a frame to see its variables (a frame also opens its file at its line).
  - **Variables & Watch**: watches first (type an expression in "Add a watch expression", Enter; × removes one; they are evaluated again at every stop and kept with the project), then the paused frame's scopes (Locals, Globals…). Tap a scope or a variable with ▸ to open it; opened ones stay open from one stop to the next. Scopes the debugger marks expensive start closed.
  - **Breakpoints**: every breakpoint of the project: the box turns it on or off, a tap on its name opens the file at its line, the pencil edits its condition, hit count and log message, × removes it, Remove All removes every one. One the debugger could not place says "not bound".
- **Console** tab (the Debug Console): the program's output, what you evaluate (blue) and the answers (green), errors (red), Tern's own notes. Type an expression at the bottom and Enter to evaluate it in the paused frame. When the debugger runs the program in a terminal (a configuration with `"console": "integratedTerminal"`), its output comes here too and what you type goes to the program while it runs.

The status bar shows a running or paused session; tap it to bring the panel back.

## Breakpoints in the editor

- Click a line number (or the column to its left) to add a breakpoint: a red dot. Click it again to remove it. F9 (VS Code keys) / ⌘F8 (JetBrains keys) / ⌃⌥K toggles one on the cursor's line.
- Right-click the line number, or press and hold it (a long press, for touch): **Add Breakpoint** / **Remove Breakpoint**, **Add Conditional Breakpoint…** (a condition such as `i > 10`, and a hit count such as `3` or `>= 5`), **Add Logpoint…** (a message such as `x is {x}`: it is written to the Debug Console instead of stopping), **Disable Breakpoint** / **Enable Breakpoint**.
- Marks: a red dot, a dot with two bars (a condition or hit count), a diamond (a logpoint), a hollow gray dot (turned off), a hollow red dot (not bound).
- When the program stops, the editor opens the file at that line, highlighted, with an arrow in the gutter.
- While paused, rest the pointer on a name (`user.name`, `$this->id`) to see its value (the language server's information shows otherwise).
- A breakpoint stays on its line number: lines added above it do not move it.
- Breakpoints and watches are kept for each project on the machine that has it (`~/.tern/debug/debug.json`), not in the project.

## Keys

| Action | VS Code / Zed keys | JetBrains keys (and Tern classic) | Every preset |
|---|---|---|---|
| Start Debugging / Continue | F5 | ⌃D | ⌃⌥D |
| Continue (Resume Program) | F5 | ⌘⌥R | |
| Pause Program | F6 | | ⌃⌥⇧P |
| Step Over | F10 | F8 | ⌃⌥S |
| Step Into | F11 | F7 | ⌃⌥T |
| Step Out | ⇧F11 | ⇧F8 | ⌃⌥⇧T |
| Stop Debugging | ⇧F5 | ⌘F2 | ⌃⌥⇧D |
| Restart Debugging | ⇧⌘F5 | | ⌃⌥R |
| Toggle Breakpoint | F9 | ⌘F8 | ⌃⌥K |
| Evaluate Expression (the selection, or the name at the cursor, in the Debug Console) | | ⌥F8 | ⌃⌥V |
| Debug Panel | ⇧⌘D | ⌘5 | |

Every one is also in the Run menu and in Find Action, and Settings → Shortcuts changes them. Macs use the F-keys for brightness and sound unless fn is held: the keys without F-keys are the same in every preset.

## Where it runs (remote projects, Tern Server)

The debugger, the program and everything the session knows (threads, stack, variables, watches, breakpoints, the Debug Console) run on the machine that has the project: this Mac for a local project; the other Mac, the Tern Server or the codespace for a remote one. Its debuggers are set up there. The window only shows the session and sends commands, so any device (another Mac, later a tablet) can watch and drive it.

Closing the laptop or losing the connection does not stop a debug session: the program stays paused at its breakpoint, or keeps running, on that machine. When the device comes back, the Debug panel shows where it is. A session nobody has looked at (no window, device or Claude asked about it) for 12 hours is stopped, and the program ends.

## What Claude can do (tern_debug)

Claude uses the same session you see, with the tool tern_debug, on the machine that has the project (it works with no window open):

- `configs` lists the configurations; `debuggers` says which debuggers are set up there
- `start` with `config` (a name) or `configuration` (a launch.json-style object), and `file`: starts and waits until it stops at a breakpoint, ends or fails (`wait_seconds`, up to 120)
- `breakpoint` with `file` and `line` (and `condition`, `hit_count`, `log_message`, or `remove`), `breakpoints`, `clear_breakpoints`
- `continue`, `next` (step over), `step_in`, `step_out`, `pause`: each waits for the next stop and says where it is, with the call stack and the locals
- `stack`, `variables` (`frame`, or `ref` for a variable's children), `evaluate` with `expression`, `output` (the Debug Console's last lines), `state`, `stop`

Its breakpoints show in your gutter and the Breakpoints list, its stops in the Debug panel; the program's output stays in the Debug Console for you to read. tern_debug asks first (Claude Code's Allow card) unless you allowed it.
