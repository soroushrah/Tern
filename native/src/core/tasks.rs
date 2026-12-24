//! Runnable tasks from what was detected (tasks.ts): Spring Boot / Maven / Gradle, Capacitor web build + sync,
//! Android APK / AAB, iOS simulator builds, package scripts. Pure functions, like today's.
use crate::core::files::run::{ProjectInfo, Toolchain};

#[derive(Clone, Debug, PartialEq)]
pub struct RunTask { pub id: String, pub group: &'static str, pub title: String, pub cmd: String, pub heavy: bool, pub needs: Vec<String>, pub steps: Vec<RunTask> }
impl RunTask { /// One from the project's files, with a pencil in Run (core/projtasks.rs).
    pub fn own(&self) -> bool { matches!(self.group, "Project" | "tasks.json") } }
fn t(id: &str, group: &'static str, title: &str, cmd: &str, heavy: bool, needs: &[&str]) -> RunTask { RunTask { id: id.into(), group, title: title.into(), cmd: cmd.into(), heavy, needs: needs.iter().map(|s| s.to_string()).collect(), steps: vec![] } }

pub fn exec_of(pm: &str) -> &'static str { match pm { "pnpm" => "pnpm exec", "yarn" => "yarn", "bun" => "bunx", _ => "npx" } }
pub fn run_of(pm: &str, script: &str) -> String { format!("{pm} run {script}") }
pub fn pick_web_build(names: &[String]) -> Option<String> {
    ["build:prod", "build:production", "build"].iter().find(|n| names.iter().any(|x| x == *n)).map(|s| s.to_string()).or_else(|| names.iter().find(|n| n.starts_with("build")).cloned())
}
pub fn gradle_flags(low: bool) -> &'static str { if low { "--no-daemon --max-workers=2 -Dorg.gradle.jvmargs=\"-Xmx1536m -XX:MaxMetaspaceSize=512m\" -Pkotlin.compiler.execution.strategy=in-process" } else { "" } }
pub fn low_ram_for(mode: &str, mem_gb: f64) -> bool { mode == "low" || (mode != "fast" && (if mem_gb == 0. { 16. } else { mem_gb }) < 12.) }
/// (0.15.0) Heavy builds side by side unless the person chose Off: never held back by the machine's size or load (the
/// owner's rule). The low-memory build flags (`low_ram_for`) only tune a build's heap, they never queue one.
pub fn parallel_for(mode: &str) -> bool { mode != "off" }
fn chain(p: &[Option<String>]) -> String { p.iter().flatten().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" && ") }

pub fn build_tasks(info: &ProjectInfo, low_ram: bool, web_build: Option<String>) -> Vec<RunTask> {
    let mut out = vec![];
    let pm = if info.pm.is_empty() { "npm" } else { info.pm.as_str() }; let ex = exec_of(pm);
    let names: Vec<String> = info.scripts.iter().map(|s| s.name.clone()).collect();
    let web = web_build.or_else(|| pick_web_build(&names));
    let web_cmd = web.as_ref().map(|w| run_of(pm, w));
    let gf = gradle_flags(low_ram);
    if let Some(jv) = &info.java {
        let g: &'static str = if jv.spring_boot { "Spring Boot" } else { "Java" };
        if jv.build == "maven" {
            let need: Vec<&str> = if jv.wrapper { vec!["JDK"] } else { vec!["JDK", "Maven"] };
            let mvn = if jv.wrapper { "./mvnw" } else { "mvn" }; let mo = if low_ram { "MAVEN_OPTS=\"-Xmx1g\" " } else { "" };
            let mut add = |id: &str, title: &str, goals: &str, heavy: bool| out.push(t(&format!("mvn:{id}"), g, title, &format!("{mo}{mvn} {goals}"), heavy, &need));
            if jv.spring_boot {
                add("run", "Run the app (spring-boot:run)", "spring-boot:run", true);
                for p in &jv.profiles { add(&format!("run:{p}"), &format!("Run with profile “{p}”"), &format!("spring-boot:run -Dspring-boot.run.profiles={p}"), true); }
                add("run:debug", "Run with the debugger on port 5005", "spring-boot:run -Dspring-boot.run.jvmArguments=\"-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=*:5005\"", true);
            }
            add("test", "Run tests", "test", true); add("package", "Package (skip tests)", "package -DskipTests", true); add("verify", "Verify (build + tests)", "verify", true); add("clean", "Clean", "clean", false);
        } else {
            let gw = if jv.wrapper { "./gradlew" } else { "gradle" }; let f = if gf.is_empty() { String::new() } else { format!(" {gf}") };
            let mut add = |id: &str, title: &str, goals: &str, heavy: bool| out.push(t(&format!("gradle:{id}"), g, title, &format!("{gw} {goals}{f}"), heavy, &["JDK"]));
            if jv.spring_boot {
                add("run", "Run the app (bootRun)", "bootRun", true);
                for p in &jv.profiles { add(&format!("run:{p}"), &format!("Run with profile “{p}”"), &format!("bootRun --args='--spring.profiles.active={p}'"), true); }
                add("run:debug", "Run with the debugger on port 5005", "bootRun --debug-jvm", true);
            }
            add("test", "Run tests", "test", true); add("build", "Build (with tests)", "build", true);
            add("bootjar", if jv.spring_boot { "Build the runnable jar (bootJar)" } else { "Assemble jar" }, if jv.spring_boot { "bootJar" } else { "jar" }, true); add("clean", "Clean", "clean", false);
        }
    }
    if let Some(cap) = &info.capacitor {
        let pod: Vec<&str> = if cap.ios == "workspace" { vec!["CocoaPods"] } else { vec![] };
        let sync = |p: &str| format!("{ex} cap sync{}", if p.is_empty() { String::new() } else { format!(" {p}") });
        let prep_all = chain(&[web_cmd.clone(), Some(sync(""))]);
        out.push(t("cap:sync-all", "Capacitor", &match &web { Some(w) => format!("Build web ({w}) + sync Android & iOS"), None => "Sync Android & iOS".into() }, &prep_all, false, &pod));
        out.push(t("cap:sync-android", "Capacitor", if web.is_some() { "Build web + sync Android" } else { "Sync Android" }, &chain(&[web_cmd.clone(), Some(sync("android"))]), false, &[]));
        out.push(t("cap:sync-ios", "Capacitor", if web.is_some() { "Build web + sync iOS" } else { "Sync iOS" }, &chain(&[web_cmd.clone(), Some(sync("ios"))]), false, &pod));
        if cap.android {
            let apk = |task: &str, path: &str| format!("(cd android && ./gradlew {task}{}) && echo \"✔ {path}\"", if gf.is_empty() { String::new() } else { format!(" {gf}") });
            let apk_debug = apk("assembleDebug", "android/app/build/outputs/apk/debug/app-debug.apk");
            let n = ["JDK", "Android SDK"];
            out.push(t("android:apk-debug", "Android", "Build debug APK (web + sync + Gradle)", &chain(&[web_cmd.clone(), Some(sync("android")), Some(apk_debug.clone())]), true, &n));
            out.push(t("android:gradle-debug", "Android", "Gradle only: assemble debug (skip web build)", &apk_debug, true, &n));
            out.push(t("android:apk-release", "Android", "Build release APK", &chain(&[web_cmd.clone(), Some(sync("android")), Some(apk("assembleRelease", "android/app/build/outputs/apk/release/"))]), true, &n));
            out.push(t("android:aab-release", "Android", "Build release bundle (AAB)", &chain(&[web_cmd.clone(), Some(sync("android")), Some(apk("bundleRelease", "android/app/build/outputs/bundle/release/"))]), true, &n));
            out.push(t("android:run", "Android", "Run on device or emulator", &chain(&[web_cmd.clone(), Some(sync("android")), Some(format!("{ex} cap run android"))]), true, &n));
            out.push(t("android:studio", "Android", "Open in Android Studio (heavy)", &format!("{ex} cap open android"), false, &[]));
        }
        if !cap.ios.is_empty() {
            let target = if cap.ios == "workspace" { "-workspace ios/App/App.xcworkspace" } else { "-project ios/App/App.xcodeproj" };
            let xb = format!("xcodebuild {target} -scheme App -configuration Debug -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' -derivedDataPath ios/build -quiet{} CODE_SIGNING_ALLOWED=NO build && echo \"✔ ios/build/Build/Products/Debug-iphonesimulator/App.app\"", if low_ram { " -jobs 2" } else { "" });
            let mut xn = vec!["Xcode"]; xn.extend(pod.iter());
            out.push(t("ios:build", "iOS", "Build for simulator (web + sync + xcodebuild)", &chain(&[web_cmd.clone(), Some(sync("ios")), Some(xb.clone())]), true, &xn));
            out.push(t("ios:xcodebuild", "iOS", "xcodebuild only (skip web build)", &xb, true, &["Xcode"]));
            out.push(t("ios:run", "iOS", "Run on simulator or device", &chain(&[web_cmd.clone(), Some(sync("ios")), Some(format!("{ex} cap run ios"))]), true, &xn));
            out.push(t("ios:xcode", "iOS", "Open in Xcode", &format!("{ex} cap open ios"), false, &["Xcode"]));
        }
        if cap.android && !cap.ios.is_empty() {
            let a = out.iter().find(|x| x.id == "android:gradle-debug").cloned().unwrap(); let i = out.iter().find(|x| x.id == "ios:xcodebuild").cloned().unwrap();
            let mut both = t("both:build", "Capacitor", "Build Android debug APK + iOS simulator app", "", true, &["JDK", "Android SDK", "Xcode"]);
            both.steps = vec![t("both:prep", "Capacitor", "Build web + sync Android & iOS", &prep_all, false, &pod), RunTask { id: "both:android".into(), ..a }, RunTask { id: "both:ios".into(), ..i }];
            out.insert(3, both);
        }
    }
    for s in &info.scripts { out.push(t(&format!("script:{}", s.name), "Scripts", &s.name, &run_of(pm, &s.name), false, &[])); }
    out
}
/// Tools a task needs that are missing: (name, how to fix)
pub fn missing_tools(task: &RunTask, tc: Option<&Toolchain>) -> Vec<(String, String)> {
    let Some(tc) = tc else { return vec![] };
    let mut all: Vec<String> = task.needs.clone(); for s in &task.steps { for n in &s.needs { if !all.contains(n) { all.push(n.clone()); } } }
    all.iter().filter_map(|n| tc.tools.iter().find(|x| &x.name == n)).filter(|x| !x.ok).map(|x| (x.name.clone(), x.fix.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::files::run::*;
    #[test]
    fn capacitor_and_spring_boot_tasks_match_todays() {
        let info = ProjectInfo { pm: "pnpm".into(), scripts: vec![Script { name: "dev".into(), cmd: "vite".into() }, Script { name: "build:prod".into(), cmd: "vite build".into() }],
            capacitor: Some(Capacitor { android: true, ios: "workspace".into(), ..Default::default() }), java: None, vue: true };
        let ts = build_tasks(&info, true, None);
        assert_eq!(ts[0].cmd, "pnpm run build:prod && pnpm exec cap sync");
        assert_eq!(ts[3].id, "both:build"); assert_eq!(ts[3].steps.len(), 3);
        let apk = ts.iter().find(|x| x.id == "android:gradle-debug").unwrap();
        assert!(apk.cmd.contains("--no-daemon --max-workers=2") && apk.heavy);
        assert!(ts.iter().any(|x| x.id == "script:dev" && x.cmd == "pnpm run dev"));
        let tc = Toolchain { tools: vec![Tool { name: "Xcode".into(), ok: false, path: String::new(), fix: "Install Xcode".into() }, Tool { name: "JDK".into(), ok: true, ..Default::default() }], ..Default::default() };
        assert_eq!(missing_tools(ts.iter().find(|x| x.id == "ios:build").unwrap(), Some(&tc)), vec![("Xcode".to_string(), "Install Xcode".to_string())]);
        let sb = ProjectInfo { java: Some(JavaInfo { build: "maven".into(), wrapper: true, spring_boot: true, profiles: vec!["dev".into()], ..Default::default() }), ..Default::default() };
        let ts = build_tasks(&sb, false, None);
        assert_eq!(ts[0].cmd, "./mvnw spring-boot:run"); assert_eq!(ts[1].title, "Run with profile “dev”");
        assert!(low_ram_for("auto", 8.) && !low_ram_for("auto", 16.) && parallel_for("auto") && parallel_for("on") && !parallel_for("off"), "Auto is always parallel, on any machine");
    }
}

/// The Run tasks of a project as the user sees them under Run (⌃R): the build tasks Tern knows, then scripts found in
/// other build files (composer, make, cargo) not covered by them.
pub fn all_tasks(info: &crate::core::files::run::ProjectInfo, low_ram: bool, web_build: Option<String>, found: Vec<(String, String, String)>) -> Vec<RunTask> {
    let mut ts = build_tasks(info, low_ram, web_build);
    let known: std::collections::HashSet<String> = ts.iter().map(|x| x.cmd.clone()).collect();
    let mut own = 0;
    for (title, cmd, group) in found {
        // (0.18.1) the project's own tasks come first: someone put them there
        if group == "Project" { ts.insert(own, RunTask { id: format!("task:{title}"), group: "Project", title, cmd, heavy: false, needs: vec![], steps: vec![] }); own += 1; continue }
        if group == "Scripts" || known.contains(&cmd) { continue }
        // (0.9.1) a language's own tasks under its own heading (Go, Cargo, Python, Django, Flask, FastAPI)
        let own: Option<&'static str> = ["Go", "Cargo", "Python", "Django", "Flask", "FastAPI", "tasks.json"].into_iter().find(|g| *g == group);
        ts.push(RunTask { id: format!("x:{cmd}"), group: own.unwrap_or("Scripts"), title: if own.is_some() { title } else { format!("{title} ({group})") }, cmd, heavy: false, needs: vec![], steps: vec![] });
    }
    ts
}
/// The tasks as Claude reads them (tern_tasks).
pub fn tasks_text(tasks: &[RunTask], tc: &crate::core::files::run::Toolchain) -> String {
    let mut s = String::from("Run tasks (run one with tern_run {\"task\": id}):\n");
    for t in tasks {
        let miss = missing_tools(t, Some(tc));
        s.push_str(&format!("- {} · id {} · {}{}{}{}\n", t.title, t.id, t.group, if t.heavy { " · heavy (runs alone unless parallel builds are on)" } else { "" },
            if let Some(why) = refused(t) { format!(" · CANNOT RUN: {why}") } else if t.steps.is_empty() { format!(" · {}", t.cmd.chars().take(300).collect::<String>()) } else { format!(" · steps: {}", t.steps.iter().map(|x| x.title.clone()).collect::<Vec<_>>().join(" → ")) },
            if miss.is_empty() { String::new() } else { format!(" · NEEDS {}", miss.iter().map(|m| format!("{} ({})", m.0, m.1)).collect::<Vec<_>>().join(", ")) }));
    }
    s.push_str(&format!("Toolchain: {}\n", tc.tools.iter().map(|x| format!("{} {}", x.name, if x.ok { "ok" } else { "missing" })).collect::<Vec<_>>().join(", ")));
    s
}
/// One command for a task (its steps one after the other).
pub fn task_command(t: &RunTask) -> String { if t.steps.is_empty() { t.cmd.clone() } else { t.steps.iter().map(task_command).collect::<Vec<_>>().join(" && ") } }

/// Run tasks found in the project (tasks.ts): npm/pnpm/yarn scripts, composer scripts, make targets, cargo, gradle.
pub fn detect_tasks(root: &str) -> Vec<(String, String, String)> {
    // (0.11.3) the Run picker and the Scripts row draw from it on every frame: kept while the files it reads (and the
    // folder: a lock file or artisan added) stay the same, and 3 s at most (the other languages' files)
    static KEPT: crate::core::memo::Memo<Vec<(String, String, String)>> = crate::core::memo::Memo::new();
    let st = crate::core::memo::stamp(&[root.to_string(), format!("{root}/package.json"), format!("{root}/composer.json"), format!("{root}/Makefile")].into_iter().chain(crate::core::projtasks::READ.iter().map(|f| format!("{root}/{f}"))).collect::<Vec<_>>());
    KEPT.get(root, std::time::Duration::from_secs(3), &st, || detect_tasks_now(root))
}
fn detect_tasks_now(root: &str) -> Vec<(String, String, String)> {
    let mut v = vec![];
    let rd = |f: &str| std::fs::read_to_string(format!("{root}/{f}")).ok();
    if let Some(pkg) = rd("package.json").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        let pm = if std::path::Path::new(&format!("{root}/pnpm-lock.yaml")).exists() { "pnpm" } else if std::path::Path::new(&format!("{root}/yarn.lock")).exists() { "yarn" } else if std::path::Path::new(&format!("{root}/bun.lockb")).exists() { "bun" } else { "npm" };
        if let Some(o) = pkg["scripts"].as_object() { for k in o.keys() { v.push((k.clone(), format!("{pm} run {k}"), "Scripts".to_string())); } }
    }
    if let Some(c) = rd("composer.json").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) { if let Some(o) = c["scripts"].as_object() { for k in o.keys() { v.push((k.clone(), format!("composer run {k}"), "Composer".into())); } } }
    if std::path::Path::new(&format!("{root}/artisan")).exists() { v.push(("serve".into(), "php artisan serve".into(), "Laravel".into())); v.push(("test".into(), "php artisan test".into(), "Laravel".into())); }
    if let Some(m) = rd("Makefile") { for l in m.lines() { if let Some(t) = l.split(':').next().filter(|t| !t.is_empty() && !t.starts_with(['\t', '.', '#', ' ']) && t.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') && l.contains(':') && !l.contains(":=")) { v.push((t.to_string(), format!("make {t}"), "Make".into())); } } }
    // (0.9.1) Go, Rust (every program, workspace members, check / clippy / bench) and Python (pytest, Django, Flask,
    // FastAPI, pyproject scripts, a virtualenv to make): core/runnables.rs
    v.extend(crate::core::runnables::lang_tasks(root));
    if std::path::Path::new(&format!("{root}/gradlew")).exists() { for (t, c) in [("build", "./gradlew build"), ("test", "./gradlew test"), ("assembleDebug", "./gradlew assembleDebug")] { v.push((t.into(), c.into(), "Gradle".into())); } }
    // (0.18.1) the project's own tasks (.tern/tasks.json), then those it has for another editor: core/projtasks.rs
    let own: Vec<_> = crate::core::projtasks::lines(root, &|n| by_name(&v, n)).into_iter().map(|(t, cmd)| (t.name, cmd, if t.own { "Project" } else { "tasks.json" }.to_string())).collect();
    v.splice(0..0, own); v
}
/// A task's command by its name; a package script as "npm: <script>" too.
fn by_name(v: &[(String, String, String)], name: &str) -> Option<String> {
    let script = name.strip_prefix("npm:").map(str::trim);
    v.iter().find(|(t, _, _)| t == name).or_else(|| script.and_then(|s| v.iter().find(|(t, _, g)| t == s && g == "Scripts"))).map(|x| x.1.clone())
}
/// Any task of Run by its name, as one command line: the project's own first. One that must not be run (a `${file}`
/// it has nothing for, a `.tern/tasks.json` that does not read) is a refusal (core/taskvars.rs).
pub fn resolve_task(root: &str, name: &str) -> Option<String> {
    use crate::core::projtasks;
    let v = detect_tasks(root);
    let found = |n: &str| by_name(&v.iter().filter(|x| !matches!(x.2.as_str(), "Project" | "tasks.json")).cloned().collect::<Vec<_>>(), n);
    projtasks::by_name(root, name, &found).or_else(|| found(name)).or_else(|| projtasks::trouble(root).map(|bad| crate::core::taskvars::refusal(&bad)))
}
/// Why a task cannot be run, if it cannot (its own command, or a step's).
pub fn refused(t: &RunTask) -> Option<String> { crate::core::taskvars::refused(&t.cmd).or_else(|| t.steps.iter().find_map(refused)) }
