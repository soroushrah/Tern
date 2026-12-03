import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openUrl } from "@tauri-apps/plugin-opener";

export interface Entry { name: string; path: string; is_dir: boolean }
export interface GitEntry { path: string; code: string }
export interface TextHit { path: string; line: number; col: number; text: string }
export interface Symbol { name: string; kind: string; path: string; line: number }
export interface KeymapChain { chain: [string, string][]; source: string }
export type LspEvent = { id: string; msg?: string; closed?: boolean };
export type TermEvent = { id: string; data?: string; exit?: boolean; code?: number | null };
export interface Script { name: string; cmd: string }
export interface Capacitor { app_id: string; app_name: string; web_dir: string; android: boolean; gradlew: boolean; ios: "" | "workspace" | "project" }
export interface ProjectInfo { pm: string; scripts: Script[]; capacitor: Capacitor | null; vue: boolean }
export interface Tool { name: string; ok: boolean; path: string; fix: string }
export interface Toolchain { mem_gb: number; java_home: string; android_home: string; developer_dir: string; tools: Tool[] }
export interface Mem { total_gb: number; used_pct: number }
export interface Slash { name: string; desc: string; source: string }
export interface Hist { id: string; title: string; mtime: number; turns: number; branch: string }
export type ClaudeEvent = { id: string; line?: string; done?: boolean; code?: number; stderr?: string };

const b64 = (t: string) => { const u = new TextEncoder().encode(t); let r = ""; u.forEach((c) => (r += String.fromCharCode(c))); return btoa(r); };
export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

// ---- in-memory demo backend, used when the UI runs in a plain browser (tests, screenshots)
const DEMO_ROOT = "/demo/shop-api";
const demoFiles: Record<string, string> = {
  [`${DEMO_ROOT}/app/Services/CheckoutService.php`]: `<?php\n\ndeclare(strict_types=1);\n\nnamespace App\\Services;\n\nuse App\\Models\\Order;\nuse Illuminate\\Support\\Facades\\DB;\n\nfinal class CheckoutService\n{\n    public function __construct(\n        private readonly PaymentGateway $gateway,\n    ) {}\n\n    public function complete(Order $order): Order\n    {\n        return DB::transaction(function () use ($order) {\n            $charge = $this->gateway->charge(\n                amount: $order->total,\n                token: $order->payment_token,\n            );\n\n            $order->update(['charge_id' => $charge->id]);\n\n            return $order->refresh();\n        });\n    }\n}\n`,
  [`${DEMO_ROOT}/app/Models/Order.php`]: `<?php\n\nnamespace App\\Models;\n\nclass Order extends Model\n{\n}\n`,
  [`${DEMO_ROOT}/resources/js/Cart.tsx`]: `export function Cart({ items }: Props) {\n  return <aside className="drawer">{items.length}</aside>\n}\n`,
  [`${DEMO_ROOT}/ranker.py`]: `@router.post("/rank")\nasync def rank(req):\n    return sorted(req.items)\n`,
  [`${DEMO_ROOT}/src/main.rs`]: `fn main() {\n    println!("hello");\n}\n`,
  [`${DEMO_ROOT}/composer.json`]: `{\n  "name": "acme/shop-api"\n}\n`,
};
const demoGit = { [`${DEMO_ROOT}/app/Services/CheckoutService.php`]: "M" };
const demoHead = demoFiles[`${DEMO_ROOT}/app/Services/CheckoutService.php`].replace("amount: $order->total,\n                token: $order->payment_token,", "amount: $order->total,\n                key: $order->idempotency_key,");
const DEMO_INFO: ProjectInfo = {
  pm: "npm", vue: true,
  scripts: [{ name: "dev", cmd: "vite" }, { name: "build:prod", cmd: "vite build --mode production" }, { name: "build", cmd: "vite build" }, { name: "lint", cmd: "eslint ." }, { name: "fail-test", cmd: "exit 1" }],
  capacitor: { app_id: "com.acme.shop", app_name: "Acme Shop", web_dir: "dist", android: true, gradlew: true, ios: "workspace" },
};
const DEMO_TOOLCHAIN: Toolchain = {
  mem_gb: 8, java_home: "/Applications/Android Studio.app/Contents/jbr/Contents/Home", android_home: "/Users/demo/Library/Android/sdk", developer_dir: "",
  tools: [
    { name: "JDK", ok: true, path: "/Applications/Android Studio.app/Contents/jbr/Contents/Home", fix: "" },
    { name: "Android SDK", ok: true, path: "/Users/demo/Library/Android/sdk", fix: "" },
    { name: "adb", ok: true, path: "/Users/demo/Library/Android/sdk/platform-tools/adb", fix: "" },
    { name: "Xcode", ok: false, path: "", fix: "Install Xcode from the App Store (iOS builds need the full app, not only the Command Line Tools)" },
    { name: "CocoaPods", ok: true, path: "/opt/homebrew/bin/pod", fix: "" },
  ],
};
const mockListeners = new Set<(e: ClaudeEvent) => void>();
const mockTermListeners = new Set<(e: TermEvent) => void>();

function demoDir(path: string): Entry[] {
  const prefix = path.endsWith("/") ? path : path + "/";
  const seen = new Map<string, Entry>();
  for (const f of Object.keys(demoFiles)) {
    if (!f.startsWith(prefix)) continue;
    const rest = f.slice(prefix.length);
    const [head, ...tail] = rest.split("/");
    seen.set(head, { name: head, path: prefix + head, is_dir: tail.length > 0 });
  }
  return [...seen.values()].sort((a, b) => Number(b.is_dir) - Number(a.is_dir) || a.name.localeCompare(b.name));
}
function demoClaude(id: string, prompt: string) {
  const emit = (o: object) => mockListeners.forEach((l) => l({ id, line: JSON.stringify(o) }));
  const ev = (event: object) => emit({ type: "stream_event", event });
  const stream = (at: number, parts: string[]) => {
    setTimeout(() => ev({ type: "content_block_start", index: 0, content_block: { type: "text", text: "" } }), at);
    parts.forEach((t, i) => setTimeout(() => ev({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: t } }), at + 80 * (i + 1)));
  };
  const first = `I'll look at that: "${prompt}".`;
  setTimeout(() => emit({ type: "system", subtype: "init", session_id: "demo-" + id }), 100);
  stream(300, [first.slice(0, 8), first.slice(8, 16), first.slice(16)]);
  setTimeout(() => emit({ type: "assistant", message: { content: [{ type: "text", text: first }] } }), 650);
  setTimeout(() => emit({ type: "assistant", message: { content: [{ type: "tool_use", id: "t1", name: "Read", input: { file_path: `${DEMO_ROOT}/app/Services/CheckoutService.php` } }] } }), 800);
  setTimeout(() => emit({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1", content: "ok" }] } }), 1000);
  const last = "Done. This is a demo reply from the in-browser mock.";
  stream(1050, [last.slice(0, 12), last.slice(12, 30), last.slice(30)]);
  setTimeout(() => emit({ type: "assistant", message: { content: [{ type: "text", text: last }] } }), 1400);
  setTimeout(() => { emit({ type: "result", subtype: "success", is_error: false }); mockListeners.forEach((l) => l({ id, done: true, code: 0 })); }, 1600);
}

export interface Wt { path: string; branch: string; base: string; base_sha: string }
export interface Change { path: string; code: string }
let demoCp = 0;
export const api = {
  listDir: (path: string): Promise<Entry[]> => (inTauri ? invoke("list_dir", { path }) : Promise.resolve(demoDir(path))),
  readFile: (path: string): Promise<string> =>
    inTauri ? invoke("read_file", { path }) : demoFiles[path] !== undefined ? Promise.resolve(demoFiles[path]) : Promise.reject("Not found"),
  writeFile: (path: string, content: string): Promise<void> => {
    if (inTauri) return invoke("write_file", { path, content });
    demoFiles[path] = content;
    return Promise.resolve();
  },
  gitStatus: (root: string): Promise<GitEntry[]> =>
    inTauri ? invoke("git_status", { root }) : Promise.resolve(Object.entries(demoGit).map(([path, code]) => ({ path, code }))),
  gitBranch: (root: string): Promise<string | null> => (inTauri ? invoke("git_branch", { root }) : Promise.resolve("main")),
  gitShowHead: (root: string, path: string): Promise<string> =>
    inTauri ? invoke("git_show_head", { root, path }) : Promise.resolve(path.endsWith("CheckoutService.php") ? demoHead : ""),
  gitRestore: (root: string, path: string): Promise<void> => (inTauri ? invoke("git_restore", { root, path }) : Promise.resolve()),
  gitAdd: (root: string, path: string): Promise<void> => (inTauri ? invoke("git_add", { root, path }) : Promise.resolve()),
  gitCommit: (root: string, message: string): Promise<string> => (inTauri ? invoke("git_commit", { root, message }) : Promise.resolve("demo")),
  searchFiles: (root: string, includeIgnored = false): Promise<string[]> => (inTauri ? invoke("search_files", { root, includeIgnored }) : Promise.resolve(Object.keys(demoFiles))),
  claudeSend: (a: { id: string; cwd: string; prompt: string; resume?: string; mode?: string }): Promise<void> => {
    if (inTauri) return invoke("claude_send", a);
    demoClaude(a.id, a.prompt);
    return Promise.resolve();
  },
  claudeSlash: (root: string): Promise<Slash[]> => (inTauri ? invoke("claude_slash", { root }) : Promise.resolve([
    { name: "review", desc: "Review the current changes", source: "project" }, { name: "pdf", desc: "Read and edit PDFs", source: "skill" }])),
  claudeHistory: (root: string): Promise<Hist[]> => (inTauri ? invoke("claude_history", { root }) : Promise.resolve([
    { id: "demo-old-1", title: "fix the cart drawer count", mtime: Math.floor(Date.now() / 1000) - 7200, turns: 4, branch: "main" },
    { id: "demo-old-2", title: "add idempotency key to checkout", mtime: Math.floor(Date.now() / 1000) - 90000, turns: 9, branch: "feature/checkout" },
    { id: "demo-old-3", title: "migrate ranker to async", mtime: Math.floor(Date.now() / 1000) - 86400 * 12, turns: 2, branch: "" }])),
  claudeTranscript: (root: string, id: string): Promise<string[]> => (inTauri ? invoke("claude_transcript", { root, id }) : Promise.resolve([
    JSON.stringify({ type: "user", message: { role: "user", content: "fix the cart drawer count" } }),
    JSON.stringify({ type: "assistant", message: { content: [{ type: "text", text: "Done: the drawer now shows the item count." }] } })])),
  // WKWebView blocks window.open; links must go through the opener plugin.
  openUrl: (url: string): Promise<void> => (inTauri ? openUrl(url) : (window.open(url, "_blank"), Promise.resolve())),
  claudeStop: (id: string): Promise<void> => (inTauri ? invoke("claude_stop", { id }) : Promise.resolve()),
  wtCreate: (root: string, name: string): Promise<Wt> => (inTauri ? invoke("wt_create", { root, name }) : Promise.resolve({ path: root + "/.tern-wt/" + name.replace(/\W+/g, "-"), branch: "tern/" + name.replace(/\W+/g, "-"), base: "main", base_sha: "base0" })),
  wtRemove: (root: string, path: string, branch: string): Promise<void> => (inTauri ? invoke("wt_remove", { root, path, branch }) : Promise.resolve()),
  wtMerge: (root: string, path: string, branch: string, message: string): Promise<string> => (inTauri ? invoke("wt_merge", { root, path, branch, message }) : Promise.resolve("merged")),
  checkpointCreate: (cwd: string, label: string): Promise<string | null> => (inTauri ? invoke("checkpoint_create", { cwd, label }) : Promise.resolve("cp" + ++demoCp)),
  checkpointFiles: (cwd: string, a: string, b?: string): Promise<Change[]> => (inTauri ? invoke("checkpoint_files", { cwd, a, b: b ?? null }) : Promise.resolve([{ path: DEMO_ROOT + "/app/Services/CheckoutService.php", code: "M" }, { path: DEMO_ROOT + "/app/New.php", code: "A" }])),
  checkpointRestore: (cwd: string, sha: string): Promise<string> => (inTauri ? invoke("checkpoint_restore", { cwd, sha }) : Promise.resolve("safety" + ++demoCp)),
  gitShowRev: (cwd: string, rev: string, path: string): Promise<string> => (inTauri ? invoke("git_show_rev", { cwd, rev, path }) : Promise.resolve(path.endsWith("CheckoutService.php") ? demoHead : "")),
  takePendingOpens: (): Promise<{ root: string; file?: string }[]> => (inTauri ? invoke("take_pending_opens") : Promise.resolve([])),
  onOpenPath: async (fn: (e: { root: string; file?: string }) => void): Promise<() => void> => {
    if (inTauri) return listen<{ root: string; file?: string }>("open-path", (e) => fn(e.payload));
    (window as unknown as { __ternOpen: typeof fn }).__ternOpen = fn; // demo/e2e: simulate `tern <folder>`
    return () => {};
  },
  installCli: (): Promise<string> => (inTauri ? invoke("install_cli") : Promise.resolve("/usr/local/bin/tern")),
  appBundle: (): Promise<string | null> => (inTauri ? invoke("app_bundle") : Promise.resolve(null)),
  onMenu: async (fn: (id: string) => void): Promise<() => void> => (inTauri ? listen<string>("menu", (e) => fn(e.payload)) : () => {}),
  onClaude: async (fn: (e: ClaudeEvent) => void): Promise<() => void> => {
    if (inTauri) return listen<ClaudeEvent>("claude", (e) => fn(e.payload));
    mockListeners.add(fn);
    return () => mockListeners.delete(fn);
  },
  pickFolder: async (): Promise<string | null> => {
    if (!inTauri) return DEMO_ROOT;
    const r = await open({ directory: true, multiple: false });
    return typeof r === "string" ? r : null;
  },
  searchText: (root: string, query: string, includeIgnored = false): Promise<TextHit[]> =>
    inTauri ? invoke("search_text", { root, query, includeIgnored }) : Promise.resolve(
      Object.entries(demoFiles).filter(([path]) => path.startsWith(root)).flatMap(([path, t]) => t.split("\n").flatMap((l, i) => (l.toLowerCase().includes(query.toLowerCase()) ? [{ path, line: i + 1, col: 1, text: l.trim() }] : [])))),
  indexSymbols: (root: string, includeIgnored = false): Promise<Symbol[]> =>
    inTauri ? invoke("index_symbols", { root, includeIgnored }) : Promise.resolve([
      { name: "CheckoutService", kind: "class", path: `${DEMO_ROOT}/app/Services/CheckoutService.php`, line: 10 },
      { name: "complete", kind: "function", path: `${DEMO_ROOT}/app/Services/CheckoutService.php`, line: 17 },
      { name: "Order", kind: "class", path: `${DEMO_ROOT}/app/Models/Order.php`, line: 5 }]),
  formatFile: (root: string, path: string): Promise<string> => {
    if (inTauri) return invoke("format_file", { root, path });
    demoFiles[path] = demoFiles[path].replace(/ +\n/g, "\n") + "// formatted\n";
    return Promise.resolve("pint");
  },
  formatterName: (root: string, path: string): Promise<string | null> => (inTauri ? invoke("formatter_name", { root, path }) : Promise.resolve(path.endsWith(".php") ? "pint" : null)),
  jetbrainsKeymap: (): Promise<KeymapChain | null> =>
    inTauri ? invoke<KeymapChain>("jetbrains_keymap").catch(() => null) : Promise.resolve(((window as unknown as { __TERN_KEYMAP__?: KeymapChain }).__TERN_KEYMAP__) ?? null),
  lspAvailable: (lang: string, root: string): Promise<string | null> => (inTauri ? invoke("lsp_available", { lang, root }) : Promise.resolve("not-installed:demo")),
  lspInitOptions: (lang: string, root: string): Promise<unknown> => (inTauri ? invoke("lsp_init_options", { lang, root }) : Promise.resolve(null)),
  lspStart: (id: string, lang: string, root: string): Promise<void> => invoke("lsp_start", { id, lang, root }),
  lspSend: (id: string, msg: string): Promise<void> => invoke("lsp_send", { id, msg }),
  lspStop: (id: string): Promise<void> => (inTauri ? invoke("lsp_stop", { id }) : Promise.resolve()),
  lspInstall: (lang: string): Promise<string> => invoke("lsp_install", { lang }),
  onLsp: async (fn: (e: LspEvent) => void): Promise<() => void> => (inTauri ? listen<LspEvent>("lsp", (e) => fn(e.payload)) : () => {}),
  termOpen: (id: string, cwd: string, cols: number, rows: number, command?: string, env?: [string, string][]): Promise<void> => {
    if (inTauri) return invoke("term_open", { id, cwd, cols, rows, command: command ?? null, env: env ?? null });
    if (command) { // demo: a "task" prints its command, then finishes (exit code 1 when the command contains "fail")
      setTimeout(() => mockTermListeners.forEach((l) => l({ id, data: b64(`$ ${command}\r\nrunning...\r\n`) })), 30);
      setTimeout(() => mockTermListeners.forEach((l) => l({ id, exit: true, code: command.includes("fail") ? 1 : 0 })), /gradlew|xcodebuild|cap run/.test(command) ? 2500 : 400);
      return Promise.resolve();
    }
    setTimeout(() => mockTermListeners.forEach((l) => l({ id, data: b64("demo terminal\r\n$ ") })), 50);
    return Promise.resolve();
  },
  projectInfo: (root: string): Promise<ProjectInfo> => (inTauri ? invoke("project_info", { root }) : Promise.resolve(DEMO_INFO)),
  toolchain: (root: string, javaHome?: string, androidHome?: string): Promise<Toolchain> => (inTauri ? invoke("toolchain", { root, javaHome: javaHome || null, androidHome: androidHome || null }) : Promise.resolve(DEMO_TOOLCHAIN)),
  taskEnvironment: (root: string, javaHome?: string, androidHome?: string): Promise<[string, string][]> => (inTauri ? invoke("task_environment", { root, javaHome: javaHome || null, androidHome: androidHome || null }) : Promise.resolve([])),
  notify: (title: string, body: string): Promise<void> => (inTauri ? invoke("notify", { title, body }) : Promise.resolve()),
  sysMemory: (): Promise<Mem> => (inTauri ? invoke("sys_memory") : Promise.resolve({ total_gb: 8, used_pct: 55 })),
  termWrite: (id: string, data: string): Promise<void> => {
    if (inTauri) return invoke("term_write", { id, data });
    mockTermListeners.forEach((l) => l({ id, data: b64(data === "\r" ? "\r\n$ " : data) }));
    return Promise.resolve();
  },
  termResize: (id: string, cols: number, rows: number): Promise<void> => (inTauri ? invoke("term_resize", { id, cols, rows }) : Promise.resolve()),
  termClose: (id: string): Promise<void> => (inTauri ? invoke("term_close", { id }) : Promise.resolve()),
  onTerm: async (fn: (e: TermEvent) => void): Promise<() => void> => {
    if (inTauri) return listen<TermEvent>("term", (e) => fn(e.payload));
    mockTermListeners.add(fn);
    return () => mockTermListeners.delete(fn);
  },
  demoRoot: DEMO_ROOT,
};
