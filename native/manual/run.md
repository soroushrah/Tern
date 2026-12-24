# Run tasks and builds

Run (the green ▶ in the title bar, or "Run Tasks (scripts, Capacitor, builds)…", default ⌃R) lists what Tern found to run in the project: package.json scripts, Capacitor sync and Android / iOS builds with Gradle and Xcode (without opening Android Studio or Xcode), Maven / Gradle and Spring Boot tasks, Composer, Laravel, Makefile, Go (every main package, tests, build, vet, golangci-lint), Cargo (every program, test, check, Clippy, bench, workspace members) and Python (pytest / unittest, Django, Flask, FastAPI, pyproject scripts, "Create virtualenv (.venv)") commands. Each task runs in its own terminal tab with the right JDK, Android SDK and Xcode set up; heavy builds queue so a small Mac is not overloaded. Claude lists the same tasks with tern_tasks and runs one (or any command) with tern_run.

To debug a program instead (breakpoints, stepping, variables): the Run menu → Start Debugging, F5 (VS Code keys) / ⌃D (JetBrains keys) / ⌃⌥D, and the Debug panel; see the topic "debug" (tern_help).

## The Run list

- Open: the ▶ button, "Run Tasks" (⌃R; the user can change the key in Settings → Shortcuts), tern_open `{"view": "run"}` or tern_action Tern.Run.
- Box: "Run a script, sync Capacitor, build an APK…". Typing filters by title and command (fuzzy, top 60). With an empty box the tasks are grouped under headers in this order: Project (the project's own, 0.18.1), Spring Boot (or Java), Capacitor, Android, iOS, Scripts, then (0.9.1) Go, Cargo, Python, Django, Flask, FastAPI (in the order the project has them).
- While Tern reads the project: "Looking at the project…". Nothing found: "No run tasks found here (package.json scripts, Capacitor, Go, Cargo, Python, Make…)"; nothing matches: "No matching tasks".
- Each row: icon, title, the command (cut at 110 characters; the combined build shows "web build + sync, then Gradle and Xcode one after the other"), and on the right "needs <tool>" in amber when a required tool is missing, or "heavy".
- ↑↓ and Enter (or click) run the task; footer "↑↓ navigate · ⏎ run"; Esc closes.
- A row whose tool is missing does not run: toast "Needs X — see the hint below", and the footer explains "X not found. <how to fix>".
- Chips row: the toolchain found (green dot = found, amber = missing): JDK and Maven for Java projects; JDK, Android SDK, Xcode and CocoaPods (only for a CocoaPods-based iOS app) for Capacitor; plus "Low-RAM builds · N GB" or "Fast builds · N GB" (this Mac's memory and the build memory mode), and on the right the package manager ("npm", "pnpm", "yarn", "bun", with " · Vue" for Vue / Nuxt).
- "Web build script" chips (Capacitor projects with scripts): choose which package script builds the web app before a sync. Saved per project. Default: `build:prod`, else `build:production`, else `build`, else the first script starting with "build".

## What Tern detects

- package.json: scripts in file order. Package manager from the `packageManager` field, overridden by a lockfile: pnpm-lock.yaml → pnpm, yarn.lock → yarn, bun.lockb / bun.lock → bun; else npm.
- Capacitor: a capacitor.config.ts / .json / .js / .mjs (appId, appName, webDir, default `dist`). Android if an `android/` folder exists. iOS as a CocoaPods workspace (`ios/App/App.xcworkspace`) or a plain project (`ios/App/App.xcodeproj`).
- Java: pom.xml (Maven) or build.gradle(.kts) (Gradle), a wrapper (`./mvnw`, `./gradlew`), Spring Boot, Kotlin, the Java version, and Spring profiles from `src/main/resources/application-<profile>.properties|yml|yaml`.
- Also (listed at the end under Scripts, titled "name (Composer)", "name (Laravel)", "name (Make)", "name (Gradle)"): composer.json scripts, `php artisan serve` / `php artisan test` when `artisan` exists, Makefile targets (`make <target>`), and Gradle wrapper build / test / assembleDebug when not already listed.
- (0.9.1) Go, Rust and Python, each under its own header (see "Go, Rust and Python" below).
- (0.18.1) The project's own tasks, first in the list under "PROJECT": **Add Task…** (at the bottom of the list) asks for a
  "Name" and a "Command" (Tab goes to the other box, Enter saves); the pencil on a task's row (or Tab on the selected one) edits it, with "Delete" (Run then says what is gone, with Undo) and
  "Open file". They are kept with the project in `.tern/tasks.json`, so they can be shared in git; on a remote project
  they are kept there. The file can be edited by hand too (comments are allowed; an edit in the form leaves them):
  `{ "tasks": [ { "name": "serve", "command": "npm start", "folder": "web", "env": { "MODE": "dev" }, "first": ["build"], "keepsRunning": true } ] }`.
  Only `name` and `command` are needed. `folder` is inside the project; `first` are tasks to run before it, by name (its
  own or any other in the list; a package script also as "npm: <script>"); `keepsRunning` is a server or a watcher that
  does not end. A file that does not read as JSON is said in red at the bottom of the list (tap it to open the file), and
  until it reads, a task it names is not run from anywhere else (another file, a package script by that name).
- (0.18.1) `${name}` in a task's command, folder and `env`: `${projectFolder}` is the project's folder
  (`${workspaceFolder}`, `${workspaceRoot}` and `${cwd}` too), `${workspaceFolderBasename}` its name, `${userHome}` your
  home folder, `${env:NAME}` a variable of the environment (empty when it is not set). They are put in wherever they
  stand, in quotes too, and a folder's name with spaces stays one word. An editor's name a task has nothing for (`${file}`,
  `${fileDirname}`, `${relativeFile}`, `${selectedText}`, `${lineNumber}`, `${config:…}`, `${input:…}`, `${command:…}`)
  stops the task before it runs: its row says so in red, and so do a tap, tern_run and a debug configuration that wants it
  first; the tasks of a machine with an older Tern are checked the same way. They are never
  the shell's: a command that uses `${file}` or `${cwd}` and may set `file` or `cwd` itself (the bare word stands in it:
  `for file in *`, `read file`, `cwd=web`, also just `echo cwd`; `--cwd=x` and `/cwd/` are fine) is not run ("This command sets cwd itself. Write $cwd for its own value."). `$file` and `$cwd` go to the shell
  as they are.
- (0.18.1) Every other `${name}` is the shell's, as in a terminal: one that is not set is empty, so `rm -rf ${out}/dist` is
  then `rm -rf /dist`. Write `${out:?}` and the shell stops there instead.
- (0.11.1) A project that already has a `.vscode/tasks.json`: its tasks are listed under "TASKS.JSON", each by its label,
  and run: shell and process tasks (`command` and `args`), npm tasks (`script`), `options.cwd`, `options.env`, and
  `dependsOn` (those first). Tern only reads that file. The pencil on such a task saves it to `.tern/tasks.json`, with
  everything it had; the project's own comes first on the same name, and stands for the old one under a new name too
  (`"replaces"` in the file).
- A debug configuration's `preLaunchTask` can name any task of the list (topic debug).

## The tasks (titles and ids)

The id is what tern_run takes. Heavy tasks are marked.
- Maven (needs JDK, and Maven when there is no `./mvnw`): Spring Boot only: "Run the app (spring-boot:run)" `mvn:run`, "Run with profile “p”" `mvn:run:p` per profile, "Run with the debugger on port 5005" `mvn:run:debug`; always: "Run tests" `mvn:test`, "Package (skip tests)" `mvn:package`, "Verify (build + tests)" `mvn:verify`, "Clean" `mvn:clean`. All heavy except Clean. In low-RAM mode `MAVEN_OPTS="-Xmx1g"` is added.
- Gradle (needs JDK; low-RAM flags appended): Spring Boot only: "Run the app (bootRun)" `gradle:run`, "Run with profile “p”" `gradle:run:p`, "Run with the debugger on port 5005" `gradle:run:debug` (`--debug-jvm`); always "Run tests" `gradle:test`, "Build (with tests)" `gradle:build`, "Build the runnable jar (bootJar)" (or "Assemble jar") `gradle:bootjar`, "Clean" `gradle:clean`.
- Capacitor (`cap` run through npx / pnpm exec / yarn / bunx): "Build web (<script>) + sync Android & iOS" (or "Sync Android & iOS" without a web build script) `cap:sync-all`, "Build web + sync Android" / "Sync Android" `cap:sync-android`, "Build web + sync iOS" / "Sync iOS" `cap:sync-ios`. With both platforms also "Build Android debug APK + iOS simulator app" `both:build` (heavy; three steps: web build + sync of both, then the Gradle debug build, then the xcodebuild simulator build). This combined task is inserted as the 4th task of the whole list, which in a Java + Capacitor project puts it among the Java tasks.
- Android (needs JDK and Android SDK; heavy): "Build debug APK (web + sync + Gradle)" `android:apk-debug` (prints ✔ android/app/build/outputs/apk/debug/app-debug.apk), "Gradle only: assemble debug (skip web build)" `android:gradle-debug`, "Build release APK" `android:apk-release`, "Build release bundle (AAB)" `android:aab-release`, "Run on device or emulator" `android:run` (`cap run android`), "Open in Android Studio (heavy)" `android:studio` (`cap open android`; not queued as heavy despite its title).
- iOS (needs Xcode, plus CocoaPods for a workspace; heavy): "Build for simulator (web + sync + xcodebuild)" `ios:build` (Debug, iphonesimulator, derived data in `ios/build`, no code signing, `-jobs 2` in low-RAM mode; prints ✔ ios/build/Build/Products/Debug-iphonesimulator/App.app), "xcodebuild only (skip web build)" `ios:xcodebuild`, "Run on simulator or device" `ios:run` (`cap run ios`), "Open in Xcode" `ios:xcode`.
- Scripts: every package.json script as `<pm> run <name>`, id `script:<name>`. Extra detected commands have ids `x:<command>`; the project's own tasks `task:<name>`.

## Build memory and order

- Settings → Runtimes → "Build memory": Auto / Low RAM / Fast. Auto means low-RAM on Macs with under 12 GB. Low-RAM Gradle flags: `--no-daemon --max-workers=2 -Dorg.gradle.jvmargs="-Xmx1536m -XX:MaxMetaspaceSize=512m" -Pkotlin.compiler.execution.strategy=in-process`; Maven gets `-Xmx1g`; xcodebuild gets `-jobs 2`.
- Settings → Runtimes → "Parallel builds": Auto / On / Off. (0.15.0) Auto and On run heavy builds side by side on any machine; with Off a heavy task waits ("waiting its turn", amber ring on its terminal tab) until the running heavy task ends. (0.15.0) Only this choice decides: a task never waits because of the machine's load.
- While local tasks run or wait, RAM use is read every 4 seconds and shown in the status bar ("RAM N%", amber above 80, red above 92), with a "N running · M queued" spinner that opens the terminal.
- Multi-step tasks: the first step runs; each later step starts only when the step before it finished successfully, otherwise it is marked skipped ("Skipped: "<title>" did not finish successfully").

## Toolchain (JDK, Android SDK, Xcode)

Found per Mac, without opening the IDEs:
- JDK: the project's JDK (Settings → Runtimes), else the "JDK path" for all projects on this Mac (Settings → Runtimes), else `$JAVA_HOME`, `/usr/libexec/java_home`, Homebrew openjdk (`/opt/homebrew/opt/openjdk*`, `/usr/local/opt/openjdk*`), SDKMAN (`~/.sdkman/candidates/java/*`), or Android Studio's bundled JDK in /Applications or ~/Applications. It must contain `bin/java`. Fix shown: "Install a JDK 17+: brew install --cask temurin@17 (or just keep Android Studio installed: Tern uses its bundled JDK without opening it)".
- Android SDK: the project's (Settings → Runtimes) / all projects' "Android SDK path", `$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, `sdk.dir` in `android/local.properties`, `~/Library/Android/sdk`, Homebrew android-commandlinetools / android-sdk. Valid if it has platform-tools, build-tools, platforms or cmdline-tools. Fix shown: install with `brew install --cask android-commandlinetools` and sdkmanager, or set the path in Settings.
- Xcode: the selected developer folder unless it is only the Command Line Tools; else any /Applications/Xcode*.app or ~/Applications. Used through `DEVELOPER_DIR`, so no `sudo xcode-select` is needed. Fix shown: "Install Xcode from the App Store (iOS builds need the full app, not only the Command Line Tools)".
- Also checked: adb (in the SDK or PATH; never shown as a chip), Maven (`mvn`, needed only without `./mvnw`), CocoaPods (`pod`).
- A project's own runtimes override the paths for all projects (e.g. one project needs JDK 17 while others use 21); its chosen Xcode is used through DEVELOPER_DIR.

## Go, Rust and Python (0.9.1)

Found where the project is; every command runs in a terminal tab with the project's runtimes (Settings → Runtimes: its Go, its Rust
toolchain, its Python virtualenv).
- Go (a go.mod at the root, or each module of a go.work): "Run the main package" `go run .`, "Run cmd/api" `go run
  ./cmd/api` for each main package (a folder whose files are `package main` with `func main()`, up to 4 levels down,
  not vendor/ or testdata/, at most 20), "Test all packages" `go test ./...`, "Build all packages" `go build ./...`,
  "Vet" `go vet ./...`, and "Lint (golangci-lint)" `golangci-lint run` when the project has a .golangci.yml / .yaml /
  .toml / .json or golangci-lint is on PATH. A go.work module's tasks run in its folder (`cd svc && …`) and say it:
  "Test all packages (svc)".
- Cargo (a Cargo.toml at the root): "Run <bin>" for every program of the crate and of the workspace's members
  (`[workspace] members`, `dir/*` too): `[[bin]]` entries, src/main.rs (the package's name), src/bin/*.rs and
  src/bin/*/main.rs: `cargo run` for a single program, `cargo run --bin <name>`, `cargo run -p <member> --bin <name>` in a
  workspace; then "Test" `cargo test`, "Check" `cargo check`, "Clippy (lints)" `cargo clippy --all-targets`, "Build"
  `cargo build`, "Benchmarks" `cargo bench` (when there is a benches/ folder or `[[bench]]`), and in a workspace "Test
  <member>" `cargo test -p <member>` for each member. Read from the manifests (cargo is not run to list them).
- Python (pyproject.toml, requirements.txt, setup.py, setup.cfg, manage.py or Pipfile at the root):
  - "Create virtualenv (.venv)" when the project has none (none chosen, no .venv / venv / env, no Poetry environment,
    no poetry.lock): `uv sync` for a uv project (uv.lock); else `uv venv` when uv is installed, else `python3 -m venv
    .venv`, each followed by installing requirements.txt when there is one (`uv pip install -r requirements.txt` /
    `.venv/bin/python -m pip install -r requirements.txt`). The Runtimes section and the "Install dependencies" bar
    (pip: `python3 -m venv .venv && .venv/bin/pip install …`) offer it too.
  - "Tests (pytest)" `python -m pytest` when the project uses pytest (pytest.ini, conftest.py, `[tool.pytest…]`, pytest
    in pyproject / requirements / setup.cfg / tox.ini, or pytest in its virtualenv), else "Tests (unittest)" `python -m
    unittest discover -v` (not for a Django project).
  - Django (manage.py): "Run server (runserver)", "Tests (manage.py test)", "Migrate", "Make migrations", "Shell"
    (`python manage.py runserver` …).
  - Flask: "Run web.site:server (flask run)" `python -m flask --app web.site:server run --debug` for `app = Flask(…)`
    (or `--app <module>` for a `create_app` factory). FastAPI: "Run api.main:app (uvicorn, reload)" `python -m uvicorn
    api.main:app --reload` for `app = FastAPI(…)` (a src layout adds `--app-dir src`). Found in the project's Python
    files up to 3 folders down (not tests/, migrations/, virtualenvs; at most 400 files, 6 apps).
  - "Script <name>" for each script of `[project.scripts]`, `[tool.poetry.scripts]` and `[tool.pdm.scripts]`: `uv run
    <name>` (uv.lock), `poetry run <name>` (Poetry), `pdm run <name>` (PDM), else `<name>` (the virtualenv's).
  - The Python of these commands: `python` with a virtualenv (the chosen one, or the project's own found by itself),
    `uv run python` / `poetry run python` / `pdm run python` for a project of theirs without one, else `python3`.
- A project's own virtualenv (.venv, venv, env, Poetry's) is its terminals' and Run tasks' Python even when nothing is
  chosen in Settings → Runtimes (VIRTUAL_ENV and its bin/ first on PATH); a choice there wins.
  (0.9.1) Not when it cannot run (its `bin/python` links to a Python that is gone: Settings → Runtimes says so under
  Python and offers "Make the virtual environment again", `python3 -m venv --clear .venv`), and never over your own
  environment: conda's (CONDA_PREFIX), a virtualenv already activated where Tern started (VIRTUAL_ENV), or pyenv's
  `.python-version` in the project (with pyenv installed). Choosing the virtualenv in Settings → Runtimes uses it anyway.
- Tests and programs also run from the editor's gutter: the ▶ beside `func TestXxx`, `#[test]`, `def test_…` and
  `func main` / `fn main` / `if __name__ == "__main__":` (topic editor, "Run from the gutter"). After a run each test's ▶
  turns green (passed), red (failed) or grey ("No test ran": none matched, or it was ignored or skipped).

## How a task runs

- Each task gets a new terminal tab named after it, in the project folder, run by the login shell (`$SHELL -l -i -c <command>`). Heavy tasks, tasks that need a tool, and commands Claude runs with tern_run get `JAVA_HOME`, `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `DEVELOPER_DIR` and a PATH starting with the JDK's bin and the SDK's platform-tools.
- Every terminal tab of the project (tasks, package commands, a plain Terminal, "Open Terminal Here") also gets the project's chosen runtimes (below): their folders first on PATH, and JAVA_HOME, VIRTUAL_ENV (a Python virtualenv), DOTNET_ROOT, RUSTUP_TOOLCHAIN, ANDROID_HOME, DEVELOPER_DIR as they apply. The user's own startup files (Homebrew's shellenv, nvm) cannot put another one first again: zsh reads them through a startup folder of Tern's (ZDOTDIR; `~/.tern/zsh-shim`, private to the user: mode 0700, checked before each use) that puts the project's first at the end; the shell history stays the user's own (`~/.zsh_history`, or their ZDOTDIR's), and a user without a ZDOTDIR of their own has none again afterwards. Another shell gets it in front of the command. Nothing chosen, or a choice the user's own shell finds first anyway (the same node, PHP, Go or Ruby): a terminal starts exactly as without Tern, with no startup folder of Tern's. A JDK / Android SDK path moved from an older Tern (below) is used by builds and Run tasks as before, not by plain terminals.
- (0.10.0) Claude's sessions of the project get the same chosen runtimes (and the project's own virtualenv): JAVA_HOME, VIRTUAL_ENV, DEVELOPER_DIR… and PATH with their folders first (here and on a Tern Server). So Claude's `./gradlew build` or `pytest` uses the JDK / venv a Run task uses. A worktree (a worker's, ⌥⌘W) has its project's runtimes in its terminals, Run tasks and Claude, and its project's virtualenv when it has none of its own. The debugger's program and build get the project's network as its terminals do.
- The terminal panel opens on the new tab. Its header has "Stop" while running or waiting, and when it ends "Run again" (and "Ask Claude to fix" when it failed). Topic terminal.
- "Run again" starts the tab's command again in a new tab with the same title, the same JDK / Android SDK environment and, for a heavy build, its turn in the heavy-build queue. A multi-step task re-runs only that tab's step; run the task from the Run list to do every step again.
- If Tern is in the background when a task ends, macOS shows a notification "Task finished" or "Task failed" with the task's title.

## Packages (0.8.5)

Tern reads the project's package managers from its manifests and lockfiles, where the project is: Composer (composer.json / composer.lock), npm / pnpm / Yarn / Bun (package.json, the manager from its lockfile as for Run tasks: pnpm-lock.yaml, yarn.lock, bun.lockb / bun.lock, package-lock.json, else `packageManager`), uv (uv.lock or `[tool.uv]`), Poetry (`[tool.poetry]` or poetry.lock), Pipenv (Pipfile), pip (requirements.txt, else pyproject.toml / setup.py), Cargo, Go modules, Maven, Gradle, Bundler (Gemfile).
- "Install dependencies" bar at the top of the file tree (above the editor, under its tabs, when the tree is hidden), when a manager's packages folder is missing or older than its lockfile: node_modules (npm, pnpm, Yarn, Bun; Yarn Plug'n'Play's .pnp.cjs), vendor (Composer; only when composer.json requires more than PHP and its extensions), the project's .venv (uv, pip; Poetry's environment wherever Poetry keeps it), vendor/bundle (Bundler, only when told to install there). Text: "<manager> dependencies are not installed: node_modules is missing" or "…: package-lock.json changed since node_modules was installed". Buttons: "Install dependencies" (the command is shown beside it and in its tooltip) runs the real command in a terminal tab named "Install dependencies (<manager>)" (composer install, npm install, pnpm install, yarn install, bun install, uv sync, poetry install, `.venv/bin/pip install -r requirements.txt` — with no virtualenv yet `python3 -m venv .venv && .venv/bin/pip install -r requirements.txt`, never the system's Python —, bundle install); "Dismiss" hides it for this project until the lockfile changes. It never runs anything by itself. It is checked again every 30 seconds (a minute for a project on another machine) and when a terminal tab ends.
- Scripts row: a project's own package.json or composer.json, when open, shows "Scripts" with a ▶ chip per script (its command in the tooltip) above the editor; a tap runs it as the Run list does (same tab, toolchain and queue). The same scripts are in Run Tasks.
- Project menu (and Find Action): "Install Dependencies" (the managers whose packages need it; none: the first one), "Add Package…", "Remove Package…", "Check for Outdated Packages" (opt-in, never automatic: a tab per manager with composer outdated --direct, npm / pnpm / yarn / bun outdated, uv pip list --outdated, poetry show --outdated, pipenv update --outdated, cargo update --dry-run, go list -u -m all, mvn versions:display-dependency-updates, bundle outdated). The menu also has "Run Tasks…" and "Runtimes…". These actions have no default key (give one in Settings → Shortcuts).
- "Add Package" / "Remove Package" dialog: a box "Package name (several: with spaces; a version as the manager writes it)", "With" chips when several managers can add (Composer, npm, Cargo…), "Dev dependency" (when the manager has one), the command it will run ("Runs: composer require --dev laravel/pint"), Cancel and Add / Remove (Enter too). Commands: composer require [--dev] / composer remove; npm install [-D] / npm uninstall; pnpm add [-D] / pnpm remove; yarn add [-D] / yarn remove; bun add [-d] / bun remove; uv add [--dev] / uv remove; poetry add [--group dev] / poetry remove; pipenv install [--dev] / pipenv uninstall; pip install / pip uninstall -y into the project's virtualenv; cargo add [--dev] / cargo remove; go get / go get <name>@none; bundle add [--group development] / bundle remove. Maven and Gradle have no such command: "No package manager here can add packages (Maven: edit its build file)". Each name is quoted for the shell. The command runs in a terminal tab named "Add <names>" / "Remove <names>".
- (0.9.1) Add Package's name box also searches the manager's registry, 0.3 s after typing stops, for the name being typed (the last one, without its version): npm's search (npm, pnpm, Yarn, Bun), Packagist (Composer), crates.io (Cargo); PyPI (pip, uv, Poetry, Pipenv) and the Go module proxy have no search, so the whole name typed is looked up as it is ("Type a package's whole name: it is looked up on PyPI (it has no search)"; a Go module is its path, `github.com/gin-gonic/gin`). Under the box: "Type to search npm", "Looking up <name> on npm…", then up to 10 rows with name, latest version and description; a tap (or ↑↓ and Enter) puts that name in the box in place of the one being typed. Nothing found: "Nothing found on npm: Add uses the name as typed" / "No package named <name> on PyPI: …". No network: "Could not reach npm (no network?): type the name as it is" (in red); Add still runs with what is typed, as before. Maven, Gradle and Bundler: no search, only typing. The lookup runs where the project is (another machine looks it up itself; an older Tern there: looked up from this device), one HTTPS request of at most 8 s, a newer key press taking its place.
- On another machine all of it is read and run there (its manifests, its lockfiles, its terminal).

## Runtimes (0.8.5)

- (0.9.1) The status bar shows the project's runtimes in a few words, for example "JDK 21 · Node 20" (a major version for JDK, Node, Android and Xcode, major.minor for the others; at most three, "+N" for more; only runtimes the project uses; nothing when it uses none). A runtime the project needs that is missing shows as "Node missing" in amber. A tap opens Settings → Runtimes. It is read once in the background where the project is when the project is opened (and again after a choice in Settings → Runtimes or "Look again"), never while drawing.

One list per project, Settings → Runtimes (topic settings has every label): JDK, Node, PHP, Python (its virtualenv), Go, Rust, Ruby, .NET, Android SDK, Xcode, each found where the project is with its version, and a choice per project. What is looked at (cheap: a JDK's `release` file, a version manager's folder name, pyvenv.cfg, Go's VERSION, Xcode's version.plist, the SDK's platforms; a program's `--version` only when nothing else says it, remembered until the program changes; never on the window's thread):
- JDK: JAVA_HOME, `/usr/libexec/java_home -V` (every JDK macOS knows), Homebrew openjdk / openjdk@N, SDKMAN, asdf, mise, /Library/Java/JavaVirtualMachines, /usr/lib/jvm, Android Studio's bundled JDK.
- Node: PATH, nvm, fnm, Volta, asdf, mise, Homebrew node / node@N. PHP: PATH, Homebrew php / php@N, Herd, asdf, mise. Python: the project's .venv / venv / env, Poetry's environment, pyenv, asdf, mise, Homebrew python@3.x, PATH python3 (not macOS's stand-in that offers to install the developer tools). Go: PATH, /usr/local/go, Homebrew, ~/sdk/go*, asdf. Rust: rustup's toolchains (chosen with RUSTUP_TOOLCHAIN), Homebrew. Ruby: rbenv, RVM, chruby, asdf, mise, Homebrew, PATH. .NET: PATH, /usr/local/share/dotnet, ~/.dotnet (its newest SDK). Android SDK: as above under Toolchain. Xcode: /Applications/Xcode*.app and ~/Applications (Macs only).
- What the project asks for: pom.xml / build.gradle's Java version, .nvmrc, .node-version, Volta or `engines.node` in package.json, composer.json's `require.php`, .python-version, pyproject's `requires-python`, go.mod's `go` line, rust-toolchain(.toml), .ruby-version, global.json, and asdf / mise's .tool-versions. Only a plain version counts (digits and dots: `20`, `3.12.1`, a leading `v` dropped); anything else a project file says there is ignored and the next file is read, so a cloned project can never put a command into an install. When the one in use does not match and another installed one does: "Use <version>".
- Auto uses the one found first (for Python the project's virtualenv; for the JDK and Android SDK the paths for all projects on this Mac, then the order above). A choice is a path, kept on the machine that has the project (`~/.tern/native/runtimes.json`; written whole, one writer at a time across Tern, Tern Server and a second window; a file that cannot be read is never written over: a copy is kept as `runtimes.bad-<time>.json` and choosing says so until the file is fixed or deleted): the project's terminal tabs, Run tasks (and the toolchain chips and "needs" checks), package commands, tern_run, and its language helpers (JDT LS's JDK, Node for npm-based helpers, the virtualenv for Python's) use it, also when Claude works there with no window open.
- Missing (needed and not found, or none with the version asked for): the fix runs the standard installer in a terminal tab where the project is, never with sudo and never by itself: JDK `brew install openjdk@21`, Node `nvm install 20` (when nvm is there) or `brew install node@20`, PHP `brew install php@8.3`, Python `brew install python@3.12`, Go `brew install go`, Rust rustup's own installer (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`), Ruby `brew install ruby`, .NET `brew install --cask dotnet-sdk`, Android SDK `brew install --cask android-commandlinetools` (Homebrew commands only where Homebrew is installed); otherwise "Download <name>" opens the official page (adoptium.net, nodejs.org, php.net, python.org, go.dev, ruby-lang.org, dotnet.microsoft.com, developer.android.com; Xcode: the App Store). A Python project without a virtualenv gets "Create a virtual environment (.venv)" (`python3 -m venv .venv`, or `uv venv` when uv is there).
- Before 0.8.5 a project's JDK / Android SDK path was kept in Settings → Editor: it moved into the project's runtimes by itself (a project on another machine when its Runtimes are first read there). The old field is emptied only once the machine that has the project confirms it is kept there (a failed move keeps it). A moved path does what it did before (builds, Run tasks, language helpers); choosing in Settings → Runtimes makes it a choice for terminals too.

## tern_packages and tern_runtimes (Claude)

- tern_packages `{"op": "list"}` lists the project's managers (id, manifest and lockfile, "NEEDS INSTALL: …" when the packages folder is missing or out of date, the install command); `install`, `add` / `remove` with `packages` (a list of names, versions allowed) and `dev`, and `outdated` run the manager's real command in a terminal tab the user watches, like tern_run (it waits up to `wait_seconds`, default 120, and returns the tab id, its state and the last lines). `manager` picks one by id when the project has several.
- tern_runtimes `{"op": "list"}` lists each runtime: used or not, the version the project asks for and where, the one in use and how it was found, the others installed there, "SUGGEST" and "FIX: …". `set` with `kind` (jdk, node, php, python, go, rust, ruby, dotnet, android, xcode) and a `path` or a `version` of one listed (neither: Auto again) makes the project's choice; `install` with `kind` (and `version`: digits and dots only, else refused) runs its fix in a terminal tab (none there: it says where to download it); `dry_run: true` returns the exact command without running it, and the answer of a run starts with "Command: <the exact command>". tern_packages' answers start with the command too; every package name is put in single quotes for the shell, and a name starting with `-` is refused.
- Both ask the user first (an Allow card) unless allowed, act on the project the user is looking at (list works for any), and on a project of another machine run there. With no Tern window showing the session, the machine answers them itself, its tabs showing in the Terminal panel when a device comes.
- Prefer them to running npm, composer, pip or brew with Bash: the user sees the command in a tab, and the project's runtimes are set up.

## tern_tasks and tern_run (Claude)

- tern_tasks: the Run tasks as the user sees them, each with title, id, group, "heavy", the command (or its steps) and "NEEDS <tool> (<fix>)" when a tool is missing, plus the toolchain line (each tool ok / missing). If Tern is still reading the project it waits up to 20 seconds.
- tern_run `{"task": "<id>"}` runs a task exactly as the Run list does (same environment, queue and steps; a multi-step task returns when its last step ends). Refused when a needed tool is missing ("… needs JDK (…) first").
- tern_run `{"command": "…", "title": "tab name"}` runs a shell command in a new terminal tab in the project folder (title defaults to the first 40 characters). It gets the project's JDK and Android SDK like a task (JAVA_HOME, ANDROID_HOME, ANDROID_SDK_ROOT, DEVELOPER_DIR, PATH; on another Mac that Mac's), but it is not queued as heavy and is not refused when a tool is missing: for Gradle / Xcode builds prefer a task id.
- It waits until the task ends or `wait_seconds` pass (default 120, at most 600) and returns the tab id, its state (finished, failed, stopped, skipped, running, waiting its turn) and the last 150 lines. A dev server or long build keeps running after that; read it later with tern_terminal, stop it with tern_run `{"stop": "<tab id>"}` (a waiting task becomes stopped).
- tern_run asks the user first (an Allow card) unless allowed. tern_tasks and tern_run work only for the project the user is looking at; otherwise they answer that the user should switch (⌘⌥P).
- Prefer tern_run over Claude's own Bash for builds, dev servers and anything long: the user sees it in a tab, the toolchain is set, and heavy builds queue.

## Projects on another Mac

Tasks, package managers, runtimes and the toolchain are detected on the other Mac (Go's, Cargo's and Python's too, and what a ▶ of the editor runs) and builds, installs and package commands run there with that Mac's JDK, SDK and Xcode; a project's runtimes are paths on that Mac, kept there. The RAM chip and the heavy-build memory check only count tasks of this Mac.

With no Tern window showing Claude's session (laptop closed, Tern quit), Claude's tern_tasks and tern_run still work: the machine lists its tasks and runs them in terminal tabs of its own, which show in the Terminal panel when a device opens the project (topic remote, "Work with no window"). A server updates itself only when no such tab runs.
