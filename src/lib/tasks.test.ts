import { describe, it, expect } from "vitest";
import { buildTasks, pickWebBuild, gradleFlags, lowRamFor, parallelFor, missingTools, execOf } from "./tasks";
import type { ProjectInfo, Toolchain } from "./api";

const info = (over: Partial<ProjectInfo> = {}): ProjectInfo => ({
  pm: "npm", vue: true,
  scripts: [{ name: "dev", cmd: "vite" }, { name: "build:prod", cmd: "x" }, { name: "build", cmd: "y" }],
  capacitor: { app_id: "com.a.b", app_name: "A", web_dir: "dist", android: true, gradlew: true, ios: "workspace" }, ...over,
});
const tc = (bad: string[] = []): Toolchain => ({ mem_gb: 8, java_home: "", android_home: "", developer_dir: "", tools: ["JDK", "Android SDK", "adb", "Xcode", "CocoaPods"].map((name) => ({ name, ok: !bad.includes(name), path: "", fix: `install ${name}` })) });
const find = (ts: ReturnType<typeof buildTasks>, id: string) => ts.find((t) => t.id === id)!;

describe("web build script", () => {
  it("prefers build:prod, then build:production, build, then any build*", () => {
    expect(pickWebBuild([{ name: "build" }, { name: "build:prod" }])).toBe("build:prod");
    expect(pickWebBuild([{ name: "dev" }, { name: "build" }])).toBe("build");
    expect(pickWebBuild([{ name: "dev" }, { name: "build-web" }])).toBe("build-web");
    expect(pickWebBuild([{ name: "dev" }])).toBeUndefined();
  });
});

describe("Capacitor tasks", () => {
  const t = buildTasks(info(), { lowRam: true });
  it("builds the web app, then syncs, then runs Gradle (low-RAM flags) for a debug APK", () => {
    const c = find(t, "android:apk-debug").cmd;
    expect(c.startsWith("npm run build:prod && npx cap sync android && (cd android && ./gradlew assembleDebug --no-daemon --max-workers=2")).toBe(true);
    expect(c).toContain("-Xmx1536m"); expect(c).toContain("kotlin.compiler.execution.strategy=in-process");
  });
  it("uses plain Gradle (daemon) in fast mode", () => {
    expect(find(buildTasks(info(), { lowRam: false }), "android:apk-debug").cmd).toContain("./gradlew assembleDebug) && echo");
    expect(gradleFlags(false)).toBe("");
  });
  it("respects the chosen web build script and the project's package manager", () => {
    const x = buildTasks(info({ pm: "pnpm" }), { lowRam: false, webBuild: "build" });
    expect(find(x, "cap:sync-all").cmd).toBe("pnpm run build && pnpm exec cap sync");
    expect(execOf("yarn")).toBe("yarn"); expect(execOf("bun")).toBe("bunx");
  });
  it("builds iOS headless with xcodebuild (workspace or project) and caps the jobs on small Macs", () => {
    const a = find(t, "ios:build").cmd;
    expect(a).toContain("-workspace ios/App/App.xcworkspace"); expect(a).toContain("-sdk iphonesimulator"); expect(a).toContain("-jobs 2");
    const spm = find(buildTasks(info({ capacitor: { ...info().capacitor!, ios: "project" } }), { lowRam: false }), "ios:build").cmd;
    expect(spm).toContain("-project ios/App/App.xcodeproj"); expect(spm).not.toContain("-jobs");
  });
  it("offers 'open in Xcode / Android Studio' and cap run for both", () => {
    expect(find(t, "ios:xcode").cmd).toBe("npx cap open ios"); expect(find(t, "android:studio").cmd).toBe("npx cap open android");
    expect(find(t, "android:run").cmd.endsWith("npx cap run android")).toBe(true); expect(find(t, "ios:run").cmd.endsWith("npx cap run ios")).toBe(true);
  });
  it("'both' = one shared web build + sync, then the two native builds", () => {
    const b = find(t, "both:build");
    expect(b.steps!.map((s) => s.id)).toEqual(["both:prep", "both:android", "both:ios"]);
    expect(b.steps![0].heavy).toBe(false); expect(b.steps![1].heavy && b.steps![2].heavy).toBe(true);
    expect(b.steps![1].cmd).not.toContain("npm run build"); // the web build is not repeated
  });
  it("only offers the platforms the project has", () => {
    const x = buildTasks(info({ capacitor: { ...info().capacitor!, ios: "" } }), { lowRam: false });
    expect(x.some((y) => y.group === "iOS")).toBe(false); expect(x.some((y) => y.id === "both:build")).toBe(false);
  });
  it("lists every package.json script, and nothing Capacitor for a plain project", () => {
    const plain = buildTasks(info({ capacitor: null }), { lowRam: false });
    expect(plain.map((p) => p.title)).toEqual(["dev", "build:prod", "build"]);
    expect(plain[1].cmd).toBe("npm run build:prod");
  });
});

describe("machine-dependent behavior", () => {
  it("low-RAM mode is automatic under 12 GB and can be forced", () => {
    expect(lowRamFor("auto", 8)).toBe(true); expect(lowRamFor("auto", 16)).toBe(false);
    expect(lowRamFor("fast", 8)).toBe(false); expect(lowRamFor("low", 32)).toBe(true);
  });
  it("parallel builds are automatic from 16 GB and can be forced", () => {
    expect(parallelFor("auto", 8)).toBe(false); expect(parallelFor("auto", 16)).toBe(true);
    expect(parallelFor("on", 8)).toBe(true); expect(parallelFor("off", 64)).toBe(false);
  });
  it("tells you which tool is missing and how to get it", () => {
    const t = buildTasks(info(), { lowRam: false });
    expect(missingTools(find(t, "ios:build"), tc(["Xcode"])).map((m) => m.name)).toEqual(["Xcode"]);
    expect(missingTools(find(t, "android:apk-debug"), tc(["Xcode"]))).toEqual([]);
    expect(missingTools(find(t, "both:build"), tc(["Xcode", "JDK"])).map((m) => m.name).sort()).toEqual(["JDK", "Xcode"]);
    expect(missingTools(find(t, "ios:build"), tc(["Xcode"]))[0].fix).toBe("install Xcode");
  });
});

describe("java / spring boot tasks", () => {
  const jv = (o = {}) => ({ build: "maven" as const, wrapper: true, spring_boot: true, kotlin: false, profiles: ["dev", "prod"], main_class: "", java_version: "21", ...o });
  const base = { pm: "npm", scripts: [], capacitor: null, vue: false };
  it("maven wrapper: run, per-profile run, tests", () => {
    const ts = buildTasks({ ...base, java: jv() } as ProjectInfo, { lowRam: false });
    expect(find(ts, "mvn:run").cmd).toBe("./mvnw spring-boot:run");
    expect(find(ts, "mvn:run:dev").cmd).toContain("-Dspring-boot.run.profiles=dev");
    expect(find(ts, "mvn:test").group).toBe("Spring Boot");
    expect(find(ts, "mvn:run").needs).toEqual(["JDK"]);
  });
  it("maven without wrapper needs Maven; low RAM caps heap", () => {
    const ts = buildTasks({ ...base, java: jv({ wrapper: false }) } as ProjectInfo, { lowRam: true });
    expect(find(ts, "mvn:run").needs).toContain("Maven");
    expect(find(ts, "mvn:run").cmd).toContain("MAVEN_OPTS");
  });
  it("gradle plain java has no run tasks", () => {
    const ts = buildTasks({ ...base, java: jv({ build: "gradle", spring_boot: false }) } as ProjectInfo, { lowRam: false });
    expect(find(ts, "gradle:test").group).toBe("Java");
    expect(ts.find((t) => t.id === "gradle:run")).toBeUndefined();
  });
  it("gradle spring boot run with profile", () => {
    const ts = buildTasks({ ...base, java: jv({ build: "gradle" }) } as ProjectInfo, { lowRam: false });
    expect(find(ts, "gradle:run:prod").cmd).toContain("--spring.profiles.active=prod");
  });
});
