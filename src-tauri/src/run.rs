//! Project tasks: package.json scripts, Capacitor (Android / iOS) and the toolchain they need.
//! Everything is detected per machine (no hard-coded paths), so the same Tern works on any Mac.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Script { pub name: String, pub cmd: String }

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Capacitor {
    pub app_id: String,
    pub app_name: String,
    pub web_dir: String,
    pub android: bool,
    pub gradlew: bool,
    /// "workspace" (CocoaPods), "project" (SPM / plain), or "" when there is no ios/ app
    pub ios: String,
}

/// A Maven or Gradle project, and whether it is Spring Boot. Found by reading a few files — no JVM, no indexing.
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct JavaInfo {
    /// "maven" or "gradle"
    pub build: String,
    pub wrapper: bool,
    pub spring_boot: bool,
    pub kotlin: bool,
    pub profiles: Vec<String>,
    pub main_class: String,
    pub java_version: String,
}

pub fn java_info_impl(r: &Path) -> Option<JavaInfo> {
    let pom = std::fs::read_to_string(r.join("pom.xml")).ok();
    let gradle = ["build.gradle.kts", "build.gradle"].iter().find_map(|f| std::fs::read_to_string(r.join(f)).ok());
    let (build, text) = match (&pom, &gradle) { (Some(p), _) => ("maven", p.clone()), (None, Some(g)) => ("gradle", g.clone()), _ => return None };
    let mut j = JavaInfo { build: build.into(), ..Default::default() };
    j.wrapper = if build == "maven" { r.join("mvnw").is_file() } else { r.join("gradlew").is_file() };
    j.spring_boot = text.contains("spring-boot") || text.contains("org.springframework.boot");
    j.kotlin = text.contains("kotlin");
    let ver = regex::Regex::new(r#"(?:<java\.version>\s*|<maven\.compiler\.(?:release|source)>\s*|JavaVersion\.VERSION_|languageVersion(?:\.set)?\(?\s*JavaLanguageVersion\.of\(|sourceCompatibility\s*=\s*['"]?)(\d+)"#).unwrap();
    j.java_version = ver.captures(&text).map(|c| c[1].to_string()).unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir(r.join("src/main/resources")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if let Some(p) = n.strip_prefix("application-") { if let Some(name) = p.strip_suffix(".properties").or_else(|| p.strip_suffix(".yml")).or_else(|| p.strip_suffix(".yaml")) { if !j.profiles.contains(&name.to_string()) { j.profiles.push(name.to_string()); } } }
        }
    }
    j.profiles.sort();
    if j.spring_boot {
        let mut stack = vec![r.join("src/main")]; let mut seen = 0;
        'o: while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { stack.push(p); }
                else if matches!(p.extension().and_then(|x| x.to_str()), Some("java") | Some("kt")) {
                    seen += 1; if seen > 800 { break 'o; }
                    if std::fs::read_to_string(&p).map(|t| t.contains("@SpringBootApplication")).unwrap_or(false) { j.main_class = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(); break 'o; }
                }
            }
        }
    }
    Some(j)
}

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct ProjectInfo {
    pub java: Option<JavaInfo>,
    pub pm: String,
    pub scripts: Vec<Script>,
    pub capacitor: Option<Capacitor>,
    pub vue: bool,
}

fn grab(text: &str, key: &str) -> String {
    // capacitor.config.ts / .js / .json: `appId: 'com.x'`, `"appId": "com.x"`
    let re = regex::Regex::new(&format!(r#"["']?{key}["']?\s*:\s*["']([^"']+)["']"#)).unwrap();
    re.captures(text).map(|c| c[1].to_string()).unwrap_or_default()
}

pub fn project_info_impl(root: &str) -> ProjectInfo {
    let r = Path::new(root);
    let mut info = ProjectInfo { pm: "npm".into(), ..Default::default() };
    let pkg: Option<serde_json::Value> = std::fs::read_to_string(r.join("package.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
    if let Some(p) = &pkg {
        if let Some(s) = p.get("scripts").and_then(|s| s.as_object()) {
            info.scripts = s.iter().map(|(k, v)| Script { name: k.clone(), cmd: v.as_str().unwrap_or("").to_string() }).collect();
        }
        let has = |k: &str| ["dependencies", "devDependencies"].iter().any(|d| p.get(*d).and_then(|x| x.get(k)).is_some());
        info.vue = has("vue") || has("nuxt");
        if let Some(pm) = p.get("packageManager").and_then(|v| v.as_str()) {
            for n in ["pnpm", "yarn", "bun", "npm"] { if pm.starts_with(n) { info.pm = n.into(); } }
        }
    }
    info.java = java_info_impl(r);
    if r.join("pnpm-lock.yaml").is_file() { info.pm = "pnpm".into(); }
    else if r.join("yarn.lock").is_file() { info.pm = "yarn".into(); }
    else if r.join("bun.lockb").is_file() || r.join("bun.lock").is_file() { info.pm = "bun".into(); }
    for f in ["capacitor.config.ts", "capacitor.config.json", "capacitor.config.js", "capacitor.config.mjs"] {
        if let Ok(t) = std::fs::read_to_string(r.join(f)) {
            let ios = if r.join("ios/App/App.xcworkspace").exists() { "workspace" } else if r.join("ios/App/App.xcodeproj").exists() { "project" } else { "" };
            info.capacitor = Some(Capacitor {
                app_id: grab(&t, "appId"), app_name: grab(&t, "appName"), web_dir: { let w = grab(&t, "webDir"); if w.is_empty() { "dist".into() } else { w } },
                android: r.join("android").is_dir(), gradlew: r.join("android/gradlew").is_file(), ios: ios.into(),
            });
            break;
        }
    }
    info
}

#[tauri::command]
pub fn project_info(root: String) -> ProjectInfo { project_info_impl(&root) }

// ---------------------------------------------------------------- toolchain
#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Tool { pub name: String, pub ok: bool, pub path: String, pub fix: String }

#[derive(Serialize, Deserialize, Debug, Clone, Default)]
pub struct Toolchain {
    pub mem_gb: f64,
    pub java_home: String,
    pub android_home: String,
    pub developer_dir: String,
    pub tools: Vec<Tool>,
}

fn exists(p: &Path) -> bool { p.exists() }
fn glob_dirs(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.file_name().map(|n| n.to_string_lossy().starts_with(prefix)).unwrap_or(false)).collect()).unwrap_or_default();
    v.sort();
    v.reverse(); // newest-looking name first
    v
}

/// A JDK from, in order: JAVA_HOME, macOS `java_home`, Homebrew, SDKMAN, then the JBR bundled with Android Studio (usable headless).
pub fn detect_java(home: &str, applications: &[PathBuf], env_java: Option<String>, mac_java: Option<String>) -> Option<PathBuf> {
    let ok = |p: &Path| p.join("bin/java").is_file();
    let mut c: Vec<PathBuf> = vec![];
    if let Some(j) = env_java.filter(|s| !s.is_empty()) { c.push(PathBuf::from(j)); }
    if let Some(j) = mac_java.filter(|s| !s.is_empty()) { c.push(PathBuf::from(j)); }
    for base in ["/opt/homebrew/opt", "/usr/local/opt"] {
        for p in glob_dirs(Path::new(base), "openjdk") { c.push(p.join("libexec/openjdk.jdk/Contents/Home")); }
    }
    for p in glob_dirs(&Path::new(home).join(".sdkman/candidates/java"), "") { c.push(p); }
    for apps in applications {
        for p in glob_dirs(apps, "Android Studio") { c.push(p.join("Contents/jbr/Contents/Home")); }
    }
    c.into_iter().find(|p| ok(p))
}

/// An Android SDK from env vars, the project's local.properties, or the usual install spots.
pub fn detect_android_sdk(root: &str, home: &str, env: &[Option<String>]) -> Option<PathBuf> {
    let valid = |p: &Path| ["platform-tools", "build-tools", "platforms", "cmdline-tools"].iter().any(|d| p.join(d).is_dir());
    let mut c: Vec<PathBuf> = env.iter().flatten().filter(|s| !s.is_empty()).map(PathBuf::from).collect();
    if let Ok(t) = std::fs::read_to_string(Path::new(root).join("android/local.properties")) {
        if let Some(l) = t.lines().find_map(|l| l.strip_prefix("sdk.dir=")) { c.push(PathBuf::from(l.trim().replace("\\:", ":"))); }
    }
    c.push(Path::new(home).join("Library/Android/sdk"));
    for p in ["/opt/homebrew/share/android-commandlinetools", "/usr/local/share/android-commandlinetools", "/opt/homebrew/share/android-sdk"] { c.push(PathBuf::from(p)); }
    c.into_iter().find(|p| valid(p))
}

/// The Xcode to build with. When `xcode-select` points at the Command Line Tools we still find a real Xcode in /Applications
/// and use it through DEVELOPER_DIR, so nobody has to run `sudo xcode-select`.
pub fn detect_xcode(selected: Option<String>, applications: &[PathBuf]) -> Option<PathBuf> {
    let real = |p: &Path| p.join("usr/bin/xcodebuild").is_file();
    let mut c: Vec<PathBuf> = vec![];
    if let Some(s) = selected.filter(|s| !s.contains("CommandLineTools")) { c.push(PathBuf::from(s)); }
    for apps in applications { for p in glob_dirs(apps, "Xcode") { c.push(p.join("Contents/Developer")); } }
    c.into_iter().find(|p| real(p))
}

fn out(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).env("PATH", crate::extras::full_path()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty())
}
fn which(name: &str) -> Option<PathBuf> {
    crate::extras::full_path().split(':').map(|d| Path::new(d).join(name)).find(|p| p.is_file())
}
pub fn mem_gb() -> f64 {
    out("sysctl", &["-n", "hw.memsize"]).and_then(|s| s.parse::<f64>().ok()).map(|b| b / 1_073_741_824.0).unwrap_or(0.0)
}
fn applications() -> Vec<PathBuf> {
    vec![PathBuf::from("/Applications"), Path::new(&crate::extras::home()).join("Applications")]
}

pub fn toolchain_impl(root: &str, java_override: &str, android_override: &str) -> Toolchain {
    let home = crate::extras::home();
    let apps = applications();
    let java = detect_java(&home, &apps, Some(java_override.to_string()).filter(|s| !s.is_empty()).or_else(|| std::env::var("JAVA_HOME").ok()),
        out("/usr/libexec/java_home", &[]));
    let sdk = detect_android_sdk(root, &home, &[Some(android_override.to_string()), std::env::var("ANDROID_HOME").ok(), std::env::var("ANDROID_SDK_ROOT").ok()]);
    let xcode = detect_xcode(out("xcode-select", &["-p"]), &apps);
    let adb = sdk.as_ref().map(|s| s.join("platform-tools/adb")).filter(|p| p.is_file()).or_else(|| which("adb"));
    let pod = which("pod");
    let mvn = which("mvn");
    let s = |p: &Option<PathBuf>| p.as_ref().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let tool = |name: &str, p: &Option<PathBuf>, fix: &str| Tool { name: name.into(), ok: p.is_some(), path: s(p), fix: if p.is_some() { String::new() } else { fix.into() } };
    Toolchain {
        mem_gb: mem_gb(),
        java_home: s(&java), android_home: s(&sdk), developer_dir: s(&xcode),
        tools: vec![
            tool("JDK", &java, "Install a JDK 17+: brew install --cask temurin@17 (or just keep Android Studio installed: Tern uses its bundled JDK without opening it)"),
            tool("Android SDK", &sdk, "Install the command-line tools: brew install --cask android-commandlinetools, then sdkmanager \"platform-tools\" \"platforms;android-34\" \"build-tools;34.0.0\" (or set the path in Settings)"),
            tool("adb", &adb, "Comes with the Android SDK platform-tools"),
            tool("Xcode", &xcode, "Install Xcode from the App Store (iOS builds need the full app, not only the Command Line Tools)"),
            tool("Maven", &mvn, "Only needed when the project has no ./mvnw: brew install maven"),
            tool("CocoaPods", &pod, "Only needed if the iOS app uses Pods: brew install cocoapods"),
        ],
    }
}

#[tauri::command]
pub async fn toolchain(root: String, java_home: Option<String>, android_home: Option<String>) -> Toolchain {
    toolchain_impl(&root, &java_home.unwrap_or_default(), &android_home.unwrap_or_default())
}

/// Environment for a build: the detected JDK / SDK / Xcode so Gradle and xcodebuild work without any shell setup.
pub fn task_env(tc: &Toolchain) -> Vec<(String, String)> {
    let mut env = vec![];
    let mut path: Vec<String> = vec![];
    if !tc.java_home.is_empty() { env.push(("JAVA_HOME".into(), tc.java_home.clone())); path.push(format!("{}/bin", tc.java_home)); }
    if !tc.android_home.is_empty() {
        env.push(("ANDROID_HOME".into(), tc.android_home.clone()));
        env.push(("ANDROID_SDK_ROOT".into(), tc.android_home.clone()));
        path.push(format!("{}/platform-tools", tc.android_home));
    }
    if !tc.developer_dir.is_empty() { env.push(("DEVELOPER_DIR".into(), tc.developer_dir.clone())); }
    if !path.is_empty() { env.push(("PATH".into(), format!("{}:{}", path.join(":"), crate::extras::full_path()))); }
    let _ = exists; // keep helper for future checks
    env
}

#[tauri::command]
pub async fn task_environment(root: String, java_home: Option<String>, android_home: Option<String>) -> Vec<(String, String)> {
    task_env(&toolchain_impl(&root, &java_home.unwrap_or_default(), &android_home.unwrap_or_default()))
}

// ---------------------------------------------------------------- notifications
/// macOS notification via osascript (no extra dependency or permission prompt of our own).
#[tauri::command]
pub async fn notify(title: String, body: String) {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let _ = Command::new("osascript").args(["-e", &format!("display notification \"{}\" with title \"{}\"", esc(&body), esc(&title))]).output();
}

// ---------------------------------------------------------------- memory
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Mem { pub total_gb: f64, pub used_pct: u32 }

/// Used memory like Activity Monitor: active + wired + compressed pages over total.
pub fn parse_vm_stat(text: &str, total_bytes: f64) -> u32 {
    let page = regex::Regex::new(r"page size of (\d+) bytes").unwrap().captures(text).and_then(|c| c[1].parse::<f64>().ok()).unwrap_or(16384.0);
    let n = |label: &str| regex::Regex::new(&format!(r"{label}:\s+(\d+)")).unwrap().captures(text).and_then(|c| c[1].parse::<f64>().ok()).unwrap_or(0.0);
    let used = (n("Pages active") + n("Pages wired down") + n("Pages occupied by compressor")) * page;
    if total_bytes <= 0.0 { 0 } else { ((used / total_bytes) * 100.0).round().min(100.0) as u32 }
}
#[tauri::command]
pub async fn sys_memory() -> Mem {
    let total = mem_gb() * 1_073_741_824.0;
    let used = out("vm_stat", &[]).map(|t| parse_vm_stat(&t, total)).unwrap_or(0);
    Mem { total_gb: total / 1_073_741_824.0, used_pct: used }
}

#[cfg(test)]
mod java_tests {
    use super::*;
    #[test]
    fn spring_boot_maven_project_is_recognised() {
        let d = std::env::temp_dir().join(format!("tern-java-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("src/main/java/com/acme")).unwrap(); std::fs::create_dir_all(d.join("src/main/resources")).unwrap();
        std::fs::write(d.join("pom.xml"), "<project><properties><java.version>21</java.version></properties><dependencies><dependency><artifactId>spring-boot-starter-web</artifactId></dependency></dependencies></project>").unwrap();
        std::fs::write(d.join("mvnw"), "#!/bin/sh").unwrap();
        std::fs::write(d.join("src/main/resources/application-dev.yml"), "a: 1").unwrap(); std::fs::write(d.join("src/main/resources/application-prod.properties"), "a=1").unwrap();
        std::fs::write(d.join("src/main/java/com/acme/ShopApplication.java"), "@SpringBootApplication\npublic class ShopApplication {}").unwrap();
        let j = java_info_impl(&d).unwrap();
        assert_eq!((j.build.as_str(), j.wrapper, j.spring_boot, j.java_version.as_str()), ("maven", true, true, "21"));
        assert_eq!(j.profiles, vec!["dev", "prod"]); assert_eq!(j.main_class, "ShopApplication");
        let g = std::env::temp_dir().join(format!("tern-gradle-{}", std::process::id())); std::fs::create_dir_all(&g).unwrap();
        std::fs::write(g.join("build.gradle.kts"), "plugins { id(\"org.springframework.boot\") version \"3.3.0\"\n kotlin(\"jvm\") }").unwrap();
        let k = java_info_impl(&g).unwrap(); assert!(k.spring_boot && k.kotlin && k.build == "gradle" && !k.wrapper);
        assert!(java_info_impl(&std::env::temp_dir().join("tern-nothing-here")).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-run-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }

    #[test]
    fn reads_scripts_in_file_order_and_detects_package_manager() {
        let d = tmp("pkg");
        fs::write(d.join("package.json"), r#"{"name":"x","scripts":{"dev":"vite","build:prod":"vite build --mode production","build":"vite build"},"dependencies":{"vue":"^3"}}"#).unwrap();
        let i = project_info_impl(d.to_str().unwrap());
        assert_eq!(i.scripts.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["dev", "build:prod", "build"]);
        assert!(i.vue && i.pm == "npm" && i.capacitor.is_none());
        fs::write(d.join("pnpm-lock.yaml"), "").unwrap();
        assert_eq!(project_info_impl(d.to_str().unwrap()).pm, "pnpm");
        fs::remove_file(d.join("pnpm-lock.yaml")).unwrap(); fs::write(d.join("yarn.lock"), "").unwrap();
        assert_eq!(project_info_impl(d.to_str().unwrap()).pm, "yarn");
    }

    #[test]
    fn detects_capacitor_projects_from_ts_and_json_configs() {
        let d = tmp("cap");
        fs::write(d.join("package.json"), "{}").unwrap();
        fs::write(d.join("capacitor.config.ts"), "const config: CapacitorConfig = {\n  appId: 'com.acme.shop',\n  appName: 'Acme Shop',\n  webDir: 'dist'\n};\n").unwrap();
        fs::create_dir_all(d.join("android")).unwrap(); fs::write(d.join("android/gradlew"), "").unwrap();
        fs::create_dir_all(d.join("ios/App/App.xcworkspace")).unwrap();
        let c = project_info_impl(d.to_str().unwrap()).capacitor.unwrap();
        assert_eq!((c.app_id.as_str(), c.app_name.as_str(), c.web_dir.as_str()), ("com.acme.shop", "Acme Shop", "dist"));
        assert!(c.android && c.gradlew && c.ios == "workspace");
        fs::remove_file(d.join("capacitor.config.ts")).unwrap();
        fs::write(d.join("capacitor.config.json"), r#"{"appId":"io.x.y","appName":"Y"}"#).unwrap();
        fs::remove_dir_all(d.join("ios/App/App.xcworkspace")).unwrap(); fs::create_dir_all(d.join("ios/App/App.xcodeproj")).unwrap();
        let c = project_info_impl(d.to_str().unwrap()).capacitor.unwrap();
        assert_eq!((c.app_id.as_str(), c.web_dir.as_str(), c.ios.as_str()), ("io.x.y", "dist", "project"));
    }

    #[test]
    fn finds_a_jdk_including_the_one_inside_android_studio() {
        let d = tmp("jdk");
        let apps = vec![d.join("Applications")];
        assert!(detect_java(d.to_str().unwrap(), &apps, None, None).is_none());
        let jbr = d.join("Applications/Android Studio.app/Contents/jbr/Contents/Home/bin");
        fs::create_dir_all(&jbr).unwrap(); fs::write(jbr.join("java"), "").unwrap();
        assert!(detect_java(d.to_str().unwrap(), &apps, None, None).unwrap().to_string_lossy().contains("Android Studio.app/Contents/jbr"));
        // an explicit JAVA_HOME wins
        let mine = d.join("jdk17/bin"); fs::create_dir_all(&mine).unwrap(); fs::write(mine.join("java"), "").unwrap();
        assert_eq!(detect_java(d.to_str().unwrap(), &apps, Some(d.join("jdk17").to_string_lossy().to_string()), None).unwrap(), d.join("jdk17"));
    }

    #[test]
    fn finds_the_android_sdk_from_env_local_properties_or_defaults() {
        let d = tmp("sdk");
        let root = d.join("app"); fs::create_dir_all(root.join("android")).unwrap();
        assert!(detect_android_sdk(root.to_str().unwrap(), d.to_str().unwrap(), &[]).is_none());
        let sdk = d.join("Library/Android/sdk/platform-tools"); fs::create_dir_all(&sdk).unwrap();
        assert!(detect_android_sdk(root.to_str().unwrap(), d.to_str().unwrap(), &[]).unwrap().ends_with("Library/Android/sdk"));
        let other = d.join("custom/platforms"); fs::create_dir_all(&other).unwrap();
        fs::write(root.join("android/local.properties"), format!("sdk.dir={}\n", d.join("custom").display())).unwrap();
        assert!(detect_android_sdk(root.to_str().unwrap(), d.to_str().unwrap(), &[]).unwrap().ends_with("custom"));
        assert!(detect_android_sdk(root.to_str().unwrap(), d.to_str().unwrap(), &[Some(d.join("custom").to_string_lossy().to_string())]).unwrap().ends_with("custom"));
    }

    #[test]
    fn uses_a_real_xcode_even_when_command_line_tools_are_selected() {
        let d = tmp("xc");
        let apps = vec![d.join("Applications")];
        assert!(detect_xcode(Some("/Library/Developer/CommandLineTools".into()), &apps).is_none());
        let x = d.join("Applications/Xcode.app/Contents/Developer/usr/bin"); fs::create_dir_all(&x).unwrap(); fs::write(x.join("xcodebuild"), "").unwrap();
        assert!(detect_xcode(Some("/Library/Developer/CommandLineTools".into()), &apps).unwrap().ends_with("Xcode.app/Contents/Developer"));
    }

    #[test]
    fn task_env_exports_the_detected_toolchain() {
        let tc = Toolchain { java_home: "/jdk".into(), android_home: "/sdk".into(), developer_dir: "/xc".into(), ..Default::default() };
        let env: std::collections::HashMap<_, _> = task_env(&tc).into_iter().collect();
        assert_eq!(env["JAVA_HOME"], "/jdk"); assert_eq!(env["ANDROID_HOME"], "/sdk"); assert_eq!(env["DEVELOPER_DIR"], "/xc");
        assert!(env["PATH"].starts_with("/jdk/bin:/sdk/platform-tools:"));
        assert!(task_env(&Toolchain::default()).is_empty());
    }

    #[test]
    fn parses_vm_stat_like_activity_monitor() {
        let t = "Mach Virtual Memory Statistics: (page size of 16384 bytes)\nPages free:   1000.\nPages active:  200000.\nPages wired down:  100000.\nPages occupied by compressor:  50000.\n";
        // (200000+100000+50000) pages * 16384 = 5.73 GB of 8 GB
        assert_eq!(parse_vm_stat(t, 8.0 * 1_073_741_824.0), 67);
    }
}
