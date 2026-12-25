# Debugging

Tern debugs programs with the debuggers people already use (the Debug Adapter Protocol): breakpoints in the editor's gutter, a Debug panel with the call stack, variables, watches, breakpoints and a Debug Console, and the usual keys.

## Languages and their debuggers

| Language | Debugger | Set up |
|---|---|---|
| Node / JavaScript / TypeScript | js-debug (Microsoft's JavaScript debugger, its standalone release) | offered at the first debugging (2 MB, checked against its SHA-256); needs Node |
| Python | debugpy | offered; installed with pip into a virtualenv of Tern's, made with the project's Python (Settings → Runtimes) |
| PHP | PHP Debug (Xdebug's own adapter) | offered (2 MB); needs Node, and Xdebug in the project's PHP |
| Go | Delve (`dlv dap`) | your own `dlv` if it is on PATH; else offered: Tern runs `go install github.com/go-delve/delve/cmd/dlv@latest` into its own folder |
| Rust / C / C++ / Objective-C / Swift | LLDB (`lldb-dap`) | on a Mac it comes with Apple's developer tools (Xcode or the Command Line Tools; Tern never opens their install dialog: it says to run `xcode-select --install`). On a Linux server `lldb-dap` or `lldb-vscode` from PATH, else Tern asks first and downloads CodeLLDB (about 50 MB) |
| Java | Microsoft's java-debug, inside the Java helper (Eclipse JDT LS) | offered (3 MB, from Maven Central, checked against its SHA-256); the Java helper loads it. A Java helper started before it was there restarts once ("The Java helper restarts with the debugger (java-debug): start debugging again when it is ready") |

Debuggers live in `~/.tern/debuggers` on the machine that has the project (never system-wide, never with sudo). A download is checked against its SHA-256 and only counts once it is unpacked completely. (0.18.2) The first debugging of a language offers its debugger in the Debug panel, with its size and where it comes from: **Install** (it counts for every project on that machine) or **Not now**.

PHP: Tern checks that the project's PHP has Xdebug (`php -m`). When it does not, it says how to add it (`pecl install xdebug`, then `zend_extension=xdebug` and `xdebug.mode=debug` in the php.ini that `php --ini` names). Tern never changes php.ini itself.

Go on a Mac: the first time, macOS itself asks for the password so that a debugger may control a program (not when its Developer Mode is on). (0.18.2) Delve builds the program first; a long first build is waited for until you press Stop.

(0.12.0) The Debug panel can be in a window of its own (for example on a second monitor while the code is in the main window): drag its rail button out of the rail, or right-click it → "Move to New Window"; opening the Debug panel then brings that window to the front (topic app: Tabs and panels in windows of their own).

## Starting

- **Start Debugging / Continue**: the ▶ button of the Debug panel, Run → Start Debugging / Continue, F5 (VS Code and Zed keys), ⌃D (JetBrains keys), ⇧F9 (JetBrains Classic keys) or ⌃⌥D (every preset; 0.9.1: Tern classic no longer has ⌃D, which deletes forward in text on a Mac). It starts the configuration picked in the panel's list (the button at the left of its toolbar), else the last one started, else the first one for the open file. While paused it continues.
- Unsaved files are saved first.
- (0.9.1) From the gutter: "Debug '<name>'" in the menu of a ▶ beside a Go, Rust or Python test or program debugs just
  that one (topic editor, "Run from the gutter"); the Debug panel opens.
- The configuration list has the project's saved configurations first: its own in `.tern/debug.json` (0.18.1), then those of a `.vscode/launch.json` it already has (only read; the project's own wins on the same name; while `.tern/debug.json` does not read as JSON, a launch.json configuration it names is not started, and the reason is said). Comments and trailing commas are fine; `${projectFolder}` (or `${workspaceFolder}`), `${file}`, `${fileBasename}`, `${fileBasenameNoExtension}`, `${fileDirname}`, `${fileExtname}`, `${relativeFile}`, `${relativeFileDirname}`, `${workspaceFolderBasename}`, `${lineNumber}`, `${selectedText}`, `${userHome}`, `${env:NAME}` and variables of the environment in capitals (`${HOME}`) are filled in; `${command:…}`, `${input:…}`, `${config:…}` and names Tern does not know are said, and the session does not start. Then the ones Tern makes for the project by itself (marked "Tern"; a saved one shows its file's name):
  - Node: the current file, package.json's `main`, and its scripts (`npm` / `pnpm` / `yarn` / `bun` `run <script>`, dev / start / serve / test first)
  - Python: the current file, pytest on the current test file, pytest for all tests, each package with a `__main__.py` as a module, Django's `manage.py runserver`
  - PHP: "PHP: Listen for Xdebug" (port 9003), "PHP: current script", and for Laravel "Laravel: php artisan serve" (with Xdebug turned on for it)
  - Go: the package of the current file, its tests, the main package
  - Rust: each binary of Cargo.toml (`cargo build --bin <name>`; cargo's JSON output says where the program is) and `cargo test`
  - C / C++ / Objective-C: "C/C++: build and debug current file" (built with `cc -g -O0` / `c++`)
  - Swift packages: `swift build` of each executable product
  - Java (0.9.1): "Java: current file" (its `main` class) and "Java: attach to port 5005" (a program started with Run tasks → "Run with the debugger on port 5005", or any JVM with `-agentlib:jdwp=…,address=5005`)
- Tern's own configurations are saved nowhere. **Add Configuration…** (in the list, the Run menu or Find Action) writes the picked one into the project's `.tern/debug.json` (made if missing: `{ "configurations": [ … ] }`) and opens it, so you can change it and share it in git. (0.9.1) It is added at the end of the file's "configurations" list as text: your comments, order and layout stay as they were; one with the same name already there is left as it is; a file whose list Tern cannot find for certain is never rewritten (it says so). A machine with an older Tern: "Tern on <machine> is older: update it there".
- The `type`s Tern knows: `node` / `pwa-node` / `chrome` / `pwa-chrome` / `msedge` (js-debug), `python` / `debugpy`, `php`, `go`, `lldb` / `lldb-dap` / `codelldb` / `cppdbg` / `rust` / `swift` (LLDB; CodeLLDB's `cargo` key works). `"debugServer": <port>` reaches a debugger already listening. (0.11.1) `"preLaunchTask"` runs first: any task of the Run list by its name, the project's own first (a package script also as "npm: <script>"; topic run); its output in the Debug Console. One that is found nowhere is said there ("preLaunchTask \"x\" is not one of the project's tasks (Run lists them): it was not run") and the session starts. (0.18.1) One that must not be run (a `${file}` it has nothing for, a `.tern/tasks.json` that does not read; topic run) is said, and the session does not start. `"postDebugTask"` runs when the session ends ("postDebugTask: <label>"; with the project's runtime and network, as the preLaunchTask). A task that keeps running (`"keepsRunning": true`; a watcher, a dev server) is started and not waited for: "preLaunchTask \"x\" keeps running in the background", and the session starts 3 seconds later. Tern's own keys: `"ternBuild": [command, args…]` runs first (and then preLaunchTask does not) (its output in the Debug Console), `"ternAdapter": {"command": [program, args…]}` runs another DAP debugger.
- **Restart Debugging** (↻, ⇧⌘F5 / ⌃⌥R) stops and starts it again; **Stop Debugging** (■, ⇧F5, ⌘F2) ends the program. (0.9.1) Stop while it sets a debugger up, builds or waits for Install ends that at once (the build and what it started) and nothing is started after it. A start that fails (a debugger error, a program crashing while it starts) leaves nothing running: the debugger is told to end the program, then the debugger and every program it started (their process groups) are stopped.
- Java (0.9.1): Start asks the project's Java helper (Eclipse JDT LS, which must be running: open a Java file of the project and wait until it is ready) to start java-debug's debugger; for "Java: current file" it also names the open file's main class (a saved configuration's `mainClass` wins; with several and none open Tern lists them), its class path and its Java. The session then runs on the machine that has the project like any other. Limits: the Java helper runs while a window has the project open, so a Java session needs that window (Claude's tern_debug and a device without the window cannot start one: they get "Java debugging starts from the Debug panel or the Run menu of a Tern window…"); Kotlin files are not debugged this way yet.
- C / C++ / Swift programs that Tern builds for debugging ("build and debug current file") go into `~/.tern/debug/builds/<project>` on the machine that has the project (only yours; never a shared temporary folder).

## The Debug panel

Shown at the bottom (the bug button on the left rail, Run → Debug Panel, ⇧⌘D with VS Code keys, ⌘5 with JetBrains keys); it opens by itself when a session starts. Drag its top edge to resize it; × hides it.

- **Toolbar**: the configuration list, then Start / Continue (▶) or Pause, **Step Over**, **Step Into**, **Step Out**, Restart, Stop, and where it is ("Paused on breakpoint · app.py:12", "Running", "Ended (exit code 0)"). Every button works by tap.
- **Debugger** tab, three columns:
  - **Threads & Call Stack**: every thread; the paused one shows its frames. Tap a thread or a frame to see its variables (a frame also opens its file at its line).
  - **Variables & Watch**: watches first (type an expression in "Add a watch expression", Enter; × removes one; they are evaluated again at every stop and kept with the project), then the paused frame's scopes (Locals, Globals…). Tap a scope or a variable with ▸ to open it; opened ones stay open from one stop to the next. Scopes the debugger marks expensive start closed.
  - **Breakpoints**: every breakpoint of the project: the box turns it on or off, a tap on its name opens the file at its line, the pencil edits its condition, hit count and log message, × removes it, Remove All removes every one. One the debugger could not place says "not bound".
- **Console** tab (the Debug Console): the program's output, what you evaluate (blue) and the answers (green), errors (red), Tern's own notes. (0.9.1) It keeps the last 5,000 lines (a line longer than 20,000 characters is cut, with …); only the lines in view are drawn, a long line shows as several rows, and it follows new output unless you scrolled up. Type an expression at the bottom and Enter to evaluate it in the paused frame. When the debugger runs the program in a terminal (a configuration with `"console": "integratedTerminal"`), its output comes here too and what you type goes to the program while it runs.

The status bar shows a running or paused session; tap it to bring the panel back.

## Breakpoints in the editor

- Click a line number (or the column to its left) to add a breakpoint: a red dot. Click it again to remove it. F9 (VS Code keys) / ⌘F8 (JetBrains keys) / ⌃⌥K toggles one on the cursor's line.
- Right-click the line number, or press and hold it (a long press, for touch): **Add Breakpoint** / **Remove Breakpoint**, **Add Conditional Breakpoint…** (a condition such as `i > 10`, and a hit count such as `3` or `>= 5`), **Add Logpoint…** (a message such as `x is {x}`: it is written to the Debug Console instead of stopping), **Disable Breakpoint** / **Enable Breakpoint**.
- Marks: a red dot, a dot with two bars (a condition or hit count), a diamond (a logpoint), a hollow gray dot (turned off), a hollow red dot (not bound).
- When the program stops, the editor opens the file at that line, highlighted, with an arrow in the gutter.
- While paused, rest the pointer on a name (`user.name`, `$this->id`) to see its value (the language helper's information shows otherwise).
- A breakpoint stays on its line number: lines added above it do not move it.
- Breakpoints and watches are kept for each project on the machine that has it (`~/.tern/debug/debug.json`), not in the project.

## Keys

| Action | VS Code / Zed keys | JetBrains, Sublime Text keys and Tern classic | JetBrains Classic keys | Every preset |
|---|---|---|---|---|
| Start Debugging / Continue | F5 | ⌃D (JetBrains only: elsewhere it deletes forward in text) | ⇧F9 | ⌃⌥D |
| Continue (Resume Program) | F5 | ⌘⌥R | F9, ⌘⌥R |  |
| Pause Program | F6 |  |  | ⌃⌥⇧P |
| Step Over | F10 | F8 | F8 | ⌃⌥S |
| Step Into | F11 | F7 | F7 | ⌃⌥T |
| Step Out | ⇧F11 | ⇧F8 | ⇧F8 | ⌃⌥⇧T |
| Stop Debugging | ⇧F5 | ⌘F2 | ⌘F2 | ⌃⌥⇧D |
| Restart Debugging | ⇧⌘F5 |  | ⌃F5 | ⌃⌥R |
| Toggle Breakpoint | F9 | ⌘F8 | ⌘F8 | ⌃⌥K |
| Evaluate Expression (the selection, or the name at the cursor, in the Debug Console) |  | ⌥F8 | ⌥F8 | ⌃⌥V |
| Debug Panel | ⇧⌘D | ⌘5 | ⌘5 |  |

Every one is also in the Run menu and in Find Action, and Settings → Shortcuts changes them. Macs use the F-keys for brightness and sound unless fn is held: the keys without F-keys are the same in every preset.

## Where it runs (remote projects, Tern Server)

The debugger, the program and everything the session knows (threads, stack, variables, watches, breakpoints, the Debug Console) run on the machine that has the project: this Mac for a local project; the other Mac, the Tern Server or the codespace for a remote one. Its debuggers are set up there. The window only shows the session and sends commands, so any device (another Mac, later a tablet) can watch and drive it.

Closing a project of this device ends its debug session (0.18.1: asked first, "Debugging"); one on another machine goes on there. Closing the laptop or losing the connection does not stop a debug session: the program stays paused at its breakpoint, or keeps running, on that machine. When the device comes back, the Debug panel shows where it is. A session nobody has looked at (no window, device or Claude asked about it) for 12 hours is stopped, and the program ends. (0.9.1) A window that has the project open counts as looking (it tells the machine every 5 minutes), so a session paused overnight with Tern open is never stopped. With no session, the Debug Console's lines of a project nobody has looked at for 30 minutes are let go on that machine (breakpoints and watches stay), and a window lets go of a project's console when the project closes. A device whose machine runs an older Tern without debugging asks again after 2 minutes, never all the time.

## What Claude can do (tern_debug)

Claude uses the same session you see, with the tool tern_debug, on the machine that has the project (it works with no window open):

- `configs` lists the configurations; `debuggers` says which debuggers are set up there
- `start` with `config` (a name) or `configuration` (a launch.json-style object), and `file`: starts and waits until it stops at a breakpoint, ends or fails (`wait_seconds`, up to 120)
- `breakpoint` with `file` and `line` (and `condition`, `hit_count`, `log_message`, or `remove`), `breakpoints`, `clear_breakpoints`
- `continue`, `next` (step over), `step_in`, `step_out`, `pause`: each waits for the next stop and says where it is, with the call stack and the locals
- `stack`, `variables` (`frame`, or `ref` for a variable's children), `evaluate` with `expression`, `output` (the Debug Console's last lines), `state`, `stop`

Its breakpoints show in your gutter and the Breakpoints list, its stops in the Debug panel; the program's output stays in the Debug Console for you to read. tern_debug asks first (Claude Code's Allow card) unless you allowed it.
