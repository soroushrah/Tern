// Turns what Tern detected (package.json scripts, Capacitor config, installed tools) into runnable tasks.
// Pure functions: nothing here touches the machine, so the same logic is unit-tested for any package manager / OS setup.
import type { ProjectInfo, Toolchain } from "./api";

export type Group = "Capacitor" | "Android" | "iOS" | "Scripts";
export interface RunTask {
  id: string; group: Group; title: string; cmd: string;
  /** Gradle / Xcode builds: queued one at a time unless parallel builds are allowed (RAM). */
  heavy: boolean;
  /** Tool names (as reported by the toolchain) that must be present. */
  needs: string[];
  /** A task made of several runs (prep first, then the rest). */
  steps?: RunTask[];
}
export interface RunCfg { lowRam: boolean; webBuild?: string }

export const execOf = (pm: string) => ({ npm: "npx", pnpm: "pnpm exec", yarn: "yarn", bun: "bunx" } as Record<string, string>)[pm] ?? "npx";
export const runOf = (pm: string, script: string) => `${pm} run ${script}`;

/** The script that builds the web app: the user's choice, else build:prod / build:production / build / the first build*. */
export function pickWebBuild(scripts: { name: string }[]): string | undefined {
  const names = scripts.map((s) => s.name);
  return ["build:prod", "build:production", "build"].find((n) => names.includes(n)) ?? names.find((n) => n.startsWith("build"));
}

/** Gradle without the IDE: a single-use JVM with a heap cap and no separate Kotlin daemon keeps an 8 GB Mac out of swap. */
export function gradleFlags(lowRam: boolean): string {
  return lowRam ? '--no-daemon --max-workers=2 -Dorg.gradle.jvmargs="-Xmx1536m -XX:MaxMetaspaceSize=512m" -Pkotlin.compiler.execution.strategy=in-process' : "";
}
export const lowRamFor = (mode: string, memGb: number) => mode === "low" || (mode !== "fast" && (memGb || 16) < 12);
export const parallelFor = (mode: string, memGb: number) => mode === "on" || (mode === "auto" && memGb >= 16);

const chain = (...p: (string | undefined | false)[]) => p.filter(Boolean).join(" && ");

export function buildTasks(info: ProjectInfo, cfg: RunCfg): RunTask[] {
  const out: RunTask[] = [];
  const pm = info.pm || "npm"; const ex = execOf(pm);
  const web = cfg.webBuild ?? pickWebBuild(info.scripts);
  const webCmd = web ? runOf(pm, web) : undefined;
  const cap = info.capacitor;
  const gf = gradleFlags(cfg.lowRam);
  if (cap) {
    const podNeeds = cap.ios === "workspace" ? ["CocoaPods"] : [];
    const sync = (p?: string) => `${ex} cap sync${p ? " " + p : ""}`;
    const prepAll = chain(webCmd, sync());
    out.push({ id: "cap:sync-all", group: "Capacitor", title: web ? `Build web (${web}) + sync Android & iOS` : "Sync Android & iOS", cmd: prepAll, heavy: false, needs: podNeeds });
    out.push({ id: "cap:sync-android", group: "Capacitor", title: web ? "Build web + sync Android" : "Sync Android", cmd: chain(webCmd, sync("android")), heavy: false, needs: [] });
    out.push({ id: "cap:sync-ios", group: "Capacitor", title: web ? "Build web + sync iOS" : "Sync iOS", cmd: chain(webCmd, sync("ios")), heavy: false, needs: podNeeds });
    if (cap.android) {
      const apk = (task: string, path: string) => `(cd android && ./gradlew ${task}${gf ? " " + gf : ""}) && echo "✔ ${path}"`;
      const apkDebug = apk("assembleDebug", "android/app/build/outputs/apk/debug/app-debug.apk");
      out.push({ id: "android:apk-debug", group: "Android", title: "Build debug APK (web + sync + Gradle)", cmd: chain(webCmd, sync("android"), apkDebug), heavy: true, needs: ["JDK", "Android SDK"] });
      out.push({ id: "android:gradle-debug", group: "Android", title: "Gradle only: assemble debug (skip web build)", cmd: apkDebug, heavy: true, needs: ["JDK", "Android SDK"] });
      out.push({ id: "android:apk-release", group: "Android", title: "Build release APK", cmd: chain(webCmd, sync("android"), apk("assembleRelease", "android/app/build/outputs/apk/release/")), heavy: true, needs: ["JDK", "Android SDK"] });
      out.push({ id: "android:aab-release", group: "Android", title: "Build release bundle (AAB)", cmd: chain(webCmd, sync("android"), apk("bundleRelease", "android/app/build/outputs/bundle/release/")), heavy: true, needs: ["JDK", "Android SDK"] });
      out.push({ id: "android:run", group: "Android", title: "Run on device or emulator", cmd: chain(webCmd, sync("android"), `${ex} cap run android`), heavy: true, needs: ["JDK", "Android SDK"] });
      out.push({ id: "android:studio", group: "Android", title: "Open in Android Studio (heavy)", cmd: `${ex} cap open android`, heavy: false, needs: [] });
    }
    if (cap.ios) {
      const target = cap.ios === "workspace" ? "-workspace ios/App/App.xcworkspace" : "-project ios/App/App.xcodeproj";
      const xb = `xcodebuild ${target} -scheme App -configuration Debug -sdk iphonesimulator -destination 'generic/platform=iOS Simulator' -derivedDataPath ios/build -quiet${cfg.lowRam ? " -jobs 2" : ""} CODE_SIGNING_ALLOWED=NO build && echo "✔ ios/build/Build/Products/Debug-iphonesimulator/App.app"`;
      out.push({ id: "ios:build", group: "iOS", title: "Build for simulator (web + sync + xcodebuild)", cmd: chain(webCmd, sync("ios"), xb), heavy: true, needs: ["Xcode", ...podNeeds] });
      out.push({ id: "ios:xcodebuild", group: "iOS", title: "xcodebuild only (skip web build)", cmd: xb, heavy: true, needs: ["Xcode"] });
      out.push({ id: "ios:run", group: "iOS", title: "Run on simulator or device", cmd: chain(webCmd, sync("ios"), `${ex} cap run ios`), heavy: true, needs: ["Xcode", ...podNeeds] });
      out.push({ id: "ios:xcode", group: "iOS", title: "Open in Xcode", cmd: `${ex} cap open ios`, heavy: false, needs: ["Xcode"] });
    }
    if (cap.android && cap.ios) {
      const [a, i] = [out.find((t) => t.id === "android:gradle-debug")!, out.find((t) => t.id === "ios:xcodebuild")!];
      out.splice(3, 0, {
        id: "both:build", group: "Capacitor", title: "Build Android debug APK + iOS simulator app", cmd: "", heavy: true, needs: ["JDK", "Android SDK", "Xcode"],
        steps: [{ id: "both:prep", group: "Capacitor", title: "Build web + sync Android & iOS", cmd: prepAll, heavy: false, needs: podNeeds }, { ...a, id: "both:android" }, { ...i, id: "both:ios" }],
      });
    }
  }
  for (const s of info.scripts) out.push({ id: "script:" + s.name, group: "Scripts", title: s.name, cmd: runOf(pm, s.name), heavy: false, needs: [] });
  return out;
}

export interface Missing { name: string; fix: string }
export function missingTools(t: RunTask, tc?: Toolchain): Missing[] {
  if (!tc) return [];
  const all = t.steps ? [...new Set([...t.needs, ...t.steps.flatMap((s) => s.needs)])] : t.needs;
  return all.map((n) => tc.tools.find((x) => x.name === n)).filter((x): x is NonNullable<typeof x> => !!x && !x.ok).map((x) => ({ name: x.name, fix: x.fix }));
}
