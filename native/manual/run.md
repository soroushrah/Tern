# Run tasks and builds

Run (the green ▶ in the title bar, or "Run Tasks (scripts, Capacitor, builds)…", default ⌃R) lists what Tern found to run in the project: package.json scripts, Capacitor sync and Android / iOS builds with Gradle and Xcode (without opening Android Studio or Xcode), Maven / Gradle and Spring Boot tasks, Composer, Laravel, Makefile and Cargo commands. Each task runs in its own terminal tab with the right JDK, Android SDK and Xcode set up; heavy builds queue so a small Mac is not overloaded. Claude lists the same tasks with tern_tasks and runs one (or any command) with tern_run.

## The Run list

- Open: the ▶ button, "Run Tasks" (⌃R; the user can change the key in Settings → Shortcuts), tern_open `{"view": "run"}` or tern_action Tern.Run.
- Box: "Run a script, sync Capacitor, build an APK…". Typing filters by title and command (fuzzy, top 60). With an empty box the tasks are grouped under headers in this order: Spring Boot (or Java), Capacitor, Android, iOS, Scripts.
- While Tern reads the project: "Looking at the project…". Nothing found: "No package.json scripts or Capacitor project found here"; nothing matches: "No matching tasks".
- Each row: icon, title, the command (cut at 110 characters; the combined build shows "web build + sync, then Gradle and Xcode one after the other"), and on the right "needs <tool>" in amber when a required tool is missing, or "heavy".
- ↑↓ and Enter (or click) run the task; footer "↑↓ navigate · ⏎ run"; Esc closes.
- A row whose tool is missing does not run: toast "Needs X — see the hint below", and the footer explains "X not found. <how to fix>".
- Chips row: the toolchain found (green dot = found, amber = missing): JDK and Maven for Java projects; JDK, Android SDK, Xcode and CocoaPods (only for a CocoaPods-based iOS app) for Capacitor; plus "Low-RAM builds · N GB" or "Fast builds · N GB" (this Mac's memory and the build memory mode), and on the right the package manager ("npm", "pnpm", "yarn", "bun", with " · Vue" for Vue / Nuxt).
- "Web build script" chips (Capacitor projects with scripts): choose which package script builds the web app before a sync. Saved per project. Default: `build:prod`, else `build:production`, else `build`, else the first script starting with "build".

## What Tern detects

- package.json: scripts in file order. Package manager from the `packageManager` field, overridden by a lockfile: pnpm-lock.yaml → pnpm, yarn.lock → yarn, bun.lockb / bun.lock → bun; else npm.
- Capacitor: a capacitor.config.ts / .json / .js / .mjs (appId, appName, webDir, default `dist`). Android if an `android/` folder exists. iOS as a CocoaPods workspace (`ios/App/App.xcworkspace`) or a plain project (`ios/App/App.xcodeproj`).
- Java: pom.xml (Maven) or build.gradle(.kts) (Gradle), a wrapper (`./mvnw`, `./gradlew`), Spring Boot, Kotlin, the Java version, and Spring profiles from `src/main/resources/application-<profile>.properties|yml|yaml`.
- Also (listed at the end under Scripts, titled "name (Composer)", "name (Laravel)", "name (Make)", "name (Cargo)", "name (Gradle)"): composer.json scripts, `php artisan serve` / `php artisan test` when `artisan` exists, Makefile targets (`make <target>`), Cargo build / run / test, and Gradle wrapper build / test / assembleDebug when not already listed.

## The tasks (titles and ids)

The id is what tern_run takes. Heavy tasks are marked.
- Maven (needs JDK, and Maven when there is no `./mvnw`): Spring Boot only: "Run the app (spring-boot:run)" `mvn:run`, "Run with profile “p”" `mvn:run:p` per profile, "Run with the debugger on port 5005" `mvn:run:debug`; always: "Run tests" `mvn:test`, "Package (skip tests)" `mvn:package`, "Verify (build + tests)" `mvn:verify`, "Clean" `mvn:clean`. All heavy except Clean. In low-RAM mode `MAVEN_OPTS="-Xmx1g"` is added.
- Gradle (needs JDK; low-RAM flags appended): Spring Boot only: "Run the app (bootRun)" `gradle:run`, "Run with profile “p”" `gradle:run:p`, "Run with the debugger on port 5005" `gradle:run:debug` (`--debug-jvm`); always "Run tests" `gradle:test`, "Build (with tests)" `gradle:build`, "Build the runnable jar (bootJar)" (or "Assemble jar") `gradle:bootjar`, "Clean" `gradle:clean`.
- Capacitor (`cap` run through npx / pnpm exec / yarn / bunx): "Build web (<script>) + sync Android & iOS" (or "Sync Android & iOS" without a web build script) `cap:sync-all`, "Build web + sync Android" / "Sync Android" `cap:sync-android`, "Build web + sync iOS" / "Sync iOS" `cap:sync-ios`. With both platforms also "Build Android debug APK + iOS simulator app" `both:build` (heavy; three steps: web build + sync of both, then the Gradle debug build, then the xcodebuild simulator build). This combined task is inserted as the 4th task of the whole list, which in a Java + Capacitor project puts it among the Java tasks.
- Android (needs JDK and Android SDK; heavy): "Build debug APK (web + sync + Gradle)" `android:apk-debug` (prints ✔ android/app/build/outputs/apk/debug/app-debug.apk), "Gradle only: assemble debug (skip web build)" `android:gradle-debug`, "Build release APK" `android:apk-release`, "Build release bundle (AAB)" `android:aab-release`, "Run on device or emulator" `android:run` (`cap run android`), "Open in Android Studio (heavy)" `android:studio` (`cap open android`; not queued as heavy despite its title).
- iOS (needs Xcode, plus CocoaPods for a workspace; heavy): "Build for simulator (web + sync + xcodebuild)" `ios:build` (Debug, iphonesimulator, derived data in `ios/build`, no code signing, `-jobs 2` in low-RAM mode; prints ✔ ios/build/Build/Products/Debug-iphonesimulator/App.app), "xcodebuild only (skip web build)" `ios:xcodebuild`, "Run on simulator or device" `ios:run` (`cap run ios`), "Open in Xcode" `ios:xcode`.
- Scripts: every package.json script as `<pm> run <name>`, id `script:<name>`. Extra detected commands have ids `x:<command>`.

## Build memory and order

- Settings → Editor → "Build memory": Auto / Low RAM / Fast. Auto means low-RAM on Macs with under 12 GB. Low-RAM Gradle flags: `--no-daemon --max-workers=2 -Dorg.gradle.jvmargs="-Xmx1536m -XX:MaxMetaspaceSize=512m" -Pkotlin.compiler.execution.strategy=in-process`; Maven gets `-Xmx1g`; xcodebuild gets `-jobs 2`.
- Settings → Editor → "Parallel builds": Auto / On / Off. Auto allows two heavy builds at once only on Macs with 16 GB or more. Otherwise a heavy task waits ("waiting its turn", amber ring on its terminal tab) until the running heavy task ends. Even with parallel builds, a second heavy task waits while RAM use is above 88 %.
- While local tasks run or wait, RAM use is read every 4 seconds and shown in the status bar ("RAM N%", amber above 80, red above 92), with a "N running · M queued" spinner that opens the terminal.
- Multi-step tasks: the first step runs; each later step starts only when the step before it finished successfully, otherwise it is marked skipped ("Skipped: "<title>" did not finish successfully").

## Toolchain (JDK, Android SDK, Xcode)

Found per Mac, without opening the IDEs:
- JDK: the project's JDK path (Settings → Editor → "JDK path · <project>"), else the global "JDK path", else `$JAVA_HOME`, `/usr/libexec/java_home`, Homebrew openjdk (`/opt/homebrew/opt/openjdk*`, `/usr/local/opt/openjdk*`), SDKMAN (`~/.sdkman/candidates/java/*`), or Android Studio's bundled JDK in /Applications or ~/Applications. It must contain `bin/java`. Fix shown: "Install a JDK 17+: brew install --cask temurin@17 (or just keep Android Studio installed: Tern uses its bundled JDK without opening it)".
- Android SDK: the project's / global "Android SDK path", `$ANDROID_HOME`, `$ANDROID_SDK_ROOT`, `sdk.dir` in `android/local.properties`, `~/Library/Android/sdk`, Homebrew android-commandlinetools / android-sdk. Valid if it has platform-tools, build-tools, platforms or cmdline-tools. Fix shown: install with `brew install --cask android-commandlinetools` and sdkmanager, or set the path in Settings.
- Xcode: the selected developer folder unless it is only the Command Line Tools; else any /Applications/Xcode*.app or ~/Applications. Used through `DEVELOPER_DIR`, so no `sudo xcode-select` is needed. Fix shown: "Install Xcode from the App Store (iOS builds need the full app, not only the Command Line Tools)".
- Also checked: adb (in the SDK or PATH; never shown as a chip), Maven (`mvn`, needed only without `./mvnw`), CocoaPods (`pod`).
- Per-project paths override the global ones (e.g. one project needs JDK 17 while others use 21).

## How a task runs

- Each task gets a new terminal tab named after it, in the project folder, run by the login shell (`$SHELL -l -i -c <command>`). Heavy tasks, tasks that need a tool, and commands Claude runs with tern_run get `JAVA_HOME`, `ANDROID_HOME`, `ANDROID_SDK_ROOT`, `DEVELOPER_DIR` and a PATH starting with the JDK's bin and the SDK's platform-tools.
- The terminal panel opens on the new tab. Its header has "Stop" while running or waiting, and when it ends "Run again" (and "Ask Claude to fix" when it failed). Topic terminal.
- "Run again" starts the tab's command again in a new tab with the same title, the same JDK / Android SDK environment and, for a heavy build, its turn in the heavy-build queue. A multi-step task re-runs only that tab's step; run the task from the Run list to do every step again.
- If Tern is in the background when a task ends, macOS shows a notification "Task finished" or "Task failed" with the task's title.

## tern_tasks and tern_run (Claude)

- tern_tasks: the Run tasks as the user sees them, each with title, id, group, "heavy", the command (or its steps) and "NEEDS <tool> (<fix>)" when a tool is missing, plus the toolchain line (each tool ok / missing). If Tern is still reading the project it waits up to 20 seconds.
- tern_run `{"task": "<id>"}` runs a task exactly as the Run list does (same environment, queue and steps; a multi-step task returns when its last step ends). Refused when a needed tool is missing ("… needs JDK (…) first").
- tern_run `{"command": "…", "title": "tab name"}` runs a shell command in a new terminal tab in the project folder (title defaults to the first 40 characters). It gets the project's JDK and Android SDK like a task (JAVA_HOME, ANDROID_HOME, ANDROID_SDK_ROOT, DEVELOPER_DIR, PATH; on another Mac that Mac's), but it is not queued as heavy and is not refused when a tool is missing: for Gradle / Xcode builds prefer a task id.
- It waits until the task ends or `wait_seconds` pass (default 120, at most 600) and returns the tab id, its state (finished, failed, stopped, skipped, running, waiting its turn) and the last 150 lines. A dev server or long build keeps running after that; read it later with tern_terminal, stop it with tern_run `{"stop": "<tab id>"}` (a waiting task becomes stopped).
- tern_run asks the user first (an Allow card) unless allowed. tern_tasks and tern_run work only for the project the user is looking at; otherwise they answer that the user should switch (⌘⌥P).
- Prefer tern_run over Claude's own Bash for builds, dev servers and anything long: the user sees it in a tab, the toolchain is set, and heavy builds queue.

## Projects on another Mac

Tasks and the toolchain are detected on the other Mac and builds run there with that Mac's JDK, SDK and Xcode; per-project JDK / SDK paths are paths on that Mac. The RAM chip and the heavy-build memory check only count tasks of this Mac.

With no Tern window showing Claude's session (laptop closed, Tern quit), Claude's tern_tasks and tern_run still work: the machine lists its tasks and runs them in terminal tabs of its own, which show in the Terminal panel when a device opens the project (topic remote, "Work with no window"). A server updates itself only when no such tab runs.
