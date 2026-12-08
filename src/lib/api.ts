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
export interface JavaInfo { build: "maven" | "gradle"; wrapper: boolean; spring_boot: boolean; kotlin: boolean; profiles: string[]; main_class: string; java_version: string }
export interface ProjectInfo { pm: string; scripts: Script[]; capacitor: Capacitor | null; vue: boolean; java?: JavaInfo | null }
export interface Tool { name: string; ok: boolean; path: string; fix: string }
export interface Toolchain { mem_gb: number; java_home: string; android_home: string; developer_dir: string; tools: Tool[] }
export interface Mem { total_gb: number; used_pct: number }
export interface Slash { name: string; desc: string; source: string }
export interface Hist { id: string; title: string; mtime: number; turns: number; branch: string }
export type ClaudeEvent = { id: string; line?: string; done?: boolean; exited?: boolean; code?: number; stderr?: string };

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
// ---- demo Claude (browser only): a scripted live session that speaks the same stream-json as the real CLI, including
// permission / question / plan requests and sub-agents, so the whole chat UI is testable without Claude.
const demoLive = new Set<string>(); const demoTimers = new Map<string, ReturnType<typeof setTimeout>[]>();
const demoAwait = new Map<string, (r: Record<string, any>) => void>(); const demoCost = new Map<string, number>();
const demoEmit = (id: string, o: object) => mockListeners.forEach((l) => l({ id, line: JSON.stringify(o) }));
const demoEv = (id: string, event: object, parent?: string) => demoEmit(id, { type: "stream_event", event, parent_tool_use_id: parent ?? null });
function demoStart(id: string, engine?: string): Promise<void> {
  demoLive.add(id);
  if (engine === "cli") { // demo CLI engine: the hidden CLI's screen, and the events the real engine sends
    demoCli.add(id);
    setTimeout(() => mockTermListeners.forEach((l) => l({ id: "clie:" + id, data: b64("\x1b[38;5;173m✻ Claude Code (demo CLI engine)\x1b[0m\r\n> ") })), 30);
    setTimeout(() => demoEmit(id, { type: "system", subtype: "init", session_id: "demo-cli-" + id, model: "claude-opus-5-5", permissionMode: "default", engine: "cli" }), 40);
    setTimeout(() => demoEmit(id, { type: "tern", what: "context", used: 212000, size: 1000000, parts: { input: 4, cacheRead: 205000, cacheWrite: 6800, output: 196 } }), 60); // from the status line
  } else demoCli.delete(id);
  return Promise.resolve();
}
const demoCli = new Set<string>(); let demoCliLine = "";
/** Keys typed into the demo CLI screen: echo them; Enter sends what was typed as if you had typed it in the real CLI. */
function demoCliKeys(id: string, data: string) {
  mockTermListeners.forEach((l) => l({ id: "clie:" + id, data: b64(data === "\r" ? "\r\n> " : data) }));
  if (data === "\r") { const t = demoCliLine.trim(); demoCliLine = ""; if (t) { demoEmit(id, { type: "tern", what: "prompt", text: t }); demoEmit(id, { type: "tern", what: "busy" }); demoTurn(id, t); } }
  else demoCliLine += data;
}
function demoStop(id: string) { (demoTimers.get(id) ?? []).forEach(clearTimeout); demoTimers.delete(id); if (demoLive.delete(id)) setTimeout(() => mockListeners.forEach((l) => l({ id, exited: true, code: 0 })), 10); }
function demoWrite(id: string, line: string): Promise<void> {
  if (!demoLive.has(id)) return Promise.reject("not-running");
  const j = JSON.parse(line);
  if (j.type === "user") {
    const c = j.message.content; const t = typeof c === "string" ? c : c.filter((b: any) => b.type === "text").map((b: any) => b.text).join(" ");
    if (demoCli.has(id) && t.trim().startsWith("/")) { // like the real engine: the CLI shows it; /model logs its result when its menu closes
      demoEmit(id, { type: "tern", what: "slash", text: t }); demoEmit(id, { type: "tern", what: "terminal", why: t.split(" ")[0] + " runs in the CLI" });
      if (t.startsWith("/status")) setTimeout(() => { demoEmit(id, { type: "tern", what: "terminal_done" }); demoEmit(id, { type: "tern", what: "notice", text: "Status dialog dismissed" }); }, 700);
      return Promise.resolve();
    }
    if (demoCli.has(id) && t.includes("background reviewers")) { // background agents: launched, the turn ends, they finish later
      demoEmit(id, { type: "tern", what: "busy" });
      ["r1", "r2"].forEach((k, i) => {
        demoEmit(id, { type: "assistant", message: { id: "bg" + k, content: [{ type: "tool_use", id: "toolu_" + k, name: "Agent", input: { description: "Reviewer " + (i + 1), subagent_type: "general-purpose", prompt: "review" } }] } });
        demoEmit(id, { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "toolu_" + k, content: "Async agent launched successfully. agentId: a" + k }] } });
        demoEmit(id, { type: "system", subtype: "task_started", tool_use_id: "toolu_" + k, task_id: "a" + k, description: "Reviewer " + (i + 1), subagent_type: "general-purpose", is_backgrounded: true });
      });
      demoEmit(id, { type: "assistant", message: { id: "bgtxt", content: [{ type: "text", text: "Both reviewers are running; I'll report when they finish." }] } });
      demoEmit(id, { type: "result", subtype: "success", is_error: false, result: "", total_cost_usd: 0.01, duration_ms: 100, num_turns: 1, usage: {} });
      setTimeout(() => ["r1", "r2"].forEach((k) => demoEmit(id, { type: "system", subtype: "task_notification", tool_use_id: "toolu_" + k, status: "completed" })), 2500);
      return Promise.resolve();
    }
    if (demoCli.has(id) && t.includes("double check")) { // what a restart race sent before the fix: your message echoed, an answer twice
      demoEmit(id, { type: "tern", what: "prompt", text: t }); demoEmit(id, { type: "tern", what: "busy" });
      const a = { type: "assistant", message: { id: "dup1", content: [{ type: "text", text: "Only once, please." }] } };
      demoEmit(id, a); setTimeout(() => { demoEmit(id, a); demoEmit(id, { type: "result", subtype: "success", is_error: false, result: "", total_cost_usd: 0.01, duration_ms: 100, num_turns: 1, usage: {} }); }, 1400);
      return Promise.resolve();
    }
    if (demoCli.has(id) && t.includes("live retry")) { // the proxy: a stream breaks off, the CLI retries, then the log line (marked streamed)
      const ev = (e: object) => demoEmit(id, { type: "stream_event", event: e });
      demoEmit(id, { type: "tern", what: "busy" });
      ev({ type: "content_block_start", content_block: { type: "text", text: "" } }); ev({ type: "content_block_delta", delta: { type: "text_delta", text: "BROKEN-OFF-ATTEMPT " } });
      setTimeout(() => {
        demoEmit(id, { type: "tern", what: "drop_open" });
        ev({ type: "content_block_start", content_block: { type: "text", text: "" } });
        ["Live ", "streamed ", "answer."].forEach((x, i) => setTimeout(() => ev({ type: "content_block_delta", delta: { type: "text_delta", text: x } }), 60 * i));
        setTimeout(() => { ev({ type: "content_block_stop" }); demoEmit(id, { type: "assistant", message: { id: "live1", content: [{ type: "text", text: "Live streamed answer." }] }, tern_streamed: true });
          demoEmit(id, { type: "result", subtype: "success", is_error: false, result: "", total_cost_usd: 0.01, duration_ms: 100, num_turns: 1, usage: {} }); }, 300);
      }, 300);
      return Promise.resolve();
    }
    if (demoCli.has(id) && t.includes("block reply")) { // the CLI logs a whole paragraph at once
      demoEmit(id, { type: "tern", what: "busy" });
      demoEmit(id, { type: "assistant", message: { id: "blk" + Date.now(), content: [{ type: "text", text: "Paragraph: " + "the CLI wrote this whole paragraph at once. ".repeat(14) }] } });
      setTimeout(() => demoEmit(id, { type: "result", subtype: "success", is_error: false, result: "", total_cost_usd: 0.01, duration_ms: 100, num_turns: 1, usage: {} }), 50);
      return Promise.resolve();
    }
    if (demoCli.has(id) && t.includes("cli dialog")) { // like an MCP server asking for input: the engine shows the CLI, then the CLI goes on
      demoEmit(id, { type: "tern", what: "busy" }); demoEmit(id, { type: "tern", what: "cli_waiting", why: "A safety check: the command removes files" });
      setTimeout(() => demoEmit(id, { type: "tern", what: "terminal_done" }), 2500);
    }
    demoTurn(id, t);
  }
  else if (j.type === "control_response") { const k = demoAwait.get(j.response.request_id); if (k) { demoAwait.delete(j.response.request_id); k(j.response.response); } }
  else if (j.type === "control_request") {
    const r = j.request;
    if (demoCli.has(id) && r.subtype !== "interrupt" && r.subtype !== "set_permission_mode") { demoEmit(id, { type: "control_response", response: { subtype: "error", request_id: j.request_id, error: `cli-engine: ${r.subtype} is not available with the CLI engine` } }); return Promise.resolve(); }
    if (r.subtype === "interrupt") {
      (demoTimers.get(id) ?? []).forEach(clearTimeout); demoTimers.set(id, []);
      demoEmit(id, { type: "control_response", response: { subtype: "success", request_id: j.request_id, response: { still_queued: [] } } });
      demoEmit(id, { type: "result", subtype: "error_during_execution", is_error: true, terminal_reason: "aborted_streaming", total_cost_usd: demoCost.get(id) ?? 0, duration_ms: 100, num_turns: 1, usage: {} });
    } else {
      const R: Record<string, unknown> = {
        set_model: { model: "claude-" + r.model + "-5-5" }, set_permission_mode: { mode: r.mode },
        list_models: { models: [
          { value: "default", resolvedModel: "claude-opus-5-5", displayName: "Default (recommended)", description: "Opus 5.5 · Best for everyday, complex tasks", supportsEffort: true, supportedEffortLevels: ["low", "medium", "high", "xhigh", "max"] },
          { value: "sonnet", resolvedModel: "claude-sonnet-5-5", displayName: "Sonnet", description: "Sonnet 5.5 · Fast and strong everyday coding", supportsEffort: true, supportedEffortLevels: ["low", "medium", "high"] },
          { value: "haiku", resolvedModel: "claude-haiku-5-5", displayName: "Haiku", description: "Haiku 5.5 · Quickest for simple tasks", supportsEffort: false, supportedEffortLevels: [] },
          { value: "opus[1m]", resolvedModel: "claude-opus-5-5", displayName: "Opus (1M context)", description: "Opus 5.5 with 1M context", supportsEffort: true, supportedEffortLevels: ["low", "medium", "high", "xhigh", "max"] }] },
        get_context_usage: { categories: [{ id: "system_prompt", name: "System prompt", tokens: 8600, kind: "used" }, { id: "system_tools", name: "System tools", tokens: 4800, kind: "used" }, { id: "messages", name: "Messages", tokens: 15400, kind: "used" }, { id: "free", name: "Free space", tokens: 971200, kind: "free" }], totalTokens: 28800, maxTokens: 1000000, percentage: 3, model: "claude-sonnet-5-5" },
        get_usage: { session: { total_cost_usd: demoCost.get(id) ?? 0, total_duration_ms: 12000 }, subscription_type: "team", rate_limits: { five_hour: { utilization: 18, resets_at: new Date(Date.now() + 7200000).toISOString() }, seven_day: { utilization: 30, resets_at: new Date(Date.now() + 86400000 * 3).toISOString() } } },
        get_status: { sections: [{ title: "Session", rows: [{ label: "Version", value: "2.1.335" }, { label: "Session kind", value: "interactive" }] }] },
        mcp_status: { mcpServers: [{ name: "browser-use", status: "connected", tools: [{}, {}] }, { name: "drawio", status: "connected", tools: [{}] }, { name: "pycharm", status: "failed", tools: [] }] },
        side_question: { response: String(r.question).startsWith("Predict the user") ? "No" : String(r.question).includes("Draft:\n") ? "Fix the failing checkout test in `app/Services/CheckoutService.php`: " + String(r.question).split("Draft:\n")[1].trim() + ". Keep the public API unchanged; done when `php artisan test` passes." : "(demo) The side answer to: " + String(r.question), synthetic: false },
        get_workspace_diff: { diff: { stats: { filesCount: 2, linesAdded: 3, linesRemoved: 2 }, perFileStats: [{ path: "a.js", added: 2, removed: 1, status: "modified" }, { path: "app/Services/CheckoutService.php", added: 1, removed: 1, status: "modified" }] } },
        ultrareview_launch: { status: "blocked", message: "Ultrareview bills as usage. Ask an admin to turn on usage credits.", actionUrl: "https://claude.ai/admin-settings/usage" },
        get_skills_dialog: { skills: [{ name: "pdf", display_name: "pdf", description: "Read and make PDFs" }, { name: "docx", display_name: "docx", description: "Word documents" }] },
        stop_task: demoStopTask(id, String(r.task_id)),
        background_tasks: { backgrounded: demoBg(id, String(r.tool_use_id)) }, get_task_output: { output: "line 1\nline 2\n" },
      };
      demoEmit(id, { type: "control_response", response: { subtype: "success", request_id: j.request_id, response: R[r.subtype] ?? {} } });
    }
  }
  return Promise.resolve();
}
/** The demo's long command: Ctrl+B moves it to the background and the turn finishes. */
function demoBg(id: string, toolUseId: string): boolean {
  if (toolUseId !== "tbash") return false;
  (demoTimers.get(id) ?? []).forEach(clearTimeout); demoTimers.set(id, []);
  const t = (ms: number, f: () => void) => demoTimers.get(id)!.push(setTimeout(f, ms));
  demoEmit(id, { type: "system", subtype: "background_tasks_changed", tasks: [{ task_id: "bg1", description: "Sleep then echo", task_type: "local_bash" }] });
  t(80, () => demoEmit(id, { type: "user", message: { content: [{ type: "tool_result", tool_use_id: "tbash", content: "Command running in background with ID: bg1" }] } }));
  t(200, () => { demoEmit(id, { type: "assistant", message: { content: [{ type: "text", text: "It is running in the background." }] } }); demoEmit(id, { type: "result", subtype: "success", is_error: false, total_cost_usd: demoCost.get(id) ?? 0, duration_ms: 300, num_turns: 1, usage: {} }); });
  return true;
}
function demoStopTask(id: string, task: string) {
  const u = task.startsWith("pt1") ? "pa1" + task.slice(3) : task.startsWith("pt2") ? "pa2" + task.slice(3) : ({ a1: "ag1" } as Record<string, string>)[task];
  if (u) demoEmit(id, { type: "system", subtype: "task_notification", task_id: task, tool_use_id: u, status: "stopped" });
  return {};
}
function demoTurn(id: string, prompt: string) {
  const timers: ReturnType<typeof setTimeout>[] = demoTimers.get(id) ?? []; demoTimers.set(id, timers);
  const at = (ms: number, f: () => void) => timers.push(setTimeout(f, ms));
  const emit = (o: object) => demoEmit(id, o);
  const stream = (ms: number, parts: string[], block = "text", parent?: string) => {
    at(ms, () => demoEv(id, { type: "content_block_start", index: 0, content_block: { type: block } }, parent));
    parts.forEach((t, i) => at(ms + 80 * (i + 1), () => demoEv(id, { type: "content_block_delta", index: 0, delta: block === "text" ? { type: "text_delta", text: t } : { type: "thinking_delta", thinking: t } }, parent)));
  };
  const finish = (ms: number, cost = 0.0123) => at(ms, () => {
    const total = (demoCost.get(id) ?? 0) + cost; demoCost.set(id, total);
    emit({ type: "result", subtype: "success", is_error: false, total_cost_usd: total, duration_ms: ms, num_turns: 2,
      usage: { input_tokens: 6, output_tokens: 412, cache_read_input_tokens: 18200, cache_creation_input_tokens: 940, output_tokens_details: { thinking_tokens: 96 } }, modelUsage: { "claude-sonnet-5-5": { contextWindow: 1000000 } } });
    if (!p.includes("decide")) at(120, () => emit({ type: "prompt_suggestion", suggestion: "Now add tests for the new code" }));
  });
  const ask = (reqId: string, tool: string, input: object, then: (r: Record<string, any>) => void) => { demoAwait.set(reqId, then);
    if (tool === "AskUserQuestion" || tool === "ExitPlanMode") emit({ type: "assistant", message: { content: [{ type: "tool_use", id: "tu-" + reqId, name: tool, input }] } }); // the tool call itself, like the real CLI
    emit({ type: "control_request", request_id: reqId, request: { subtype: "can_use_tool", tool_name: tool, input, tool_use_id: "tu-" + reqId, permission_suggestions: [{ type: "setMode", mode: "acceptEdits", destination: "session" }] } }); };
  const p = prompt.toLowerCase();
  at(60, () => emit({ type: "system", subtype: "init", session_id: "demo-" + id, model: "claude-sonnet-5-5", claude_code_version: "2.1.335", permissionMode: "acceptEdits", tools: new Array(69).fill("t"),
    mcp_servers: [{ name: "browser-use", status: "connected" }, { name: "drawio", status: "connected" }, { name: "pycharm", status: "failed" }], agents: ["Explore", "general-purpose", "Plan"], skills: ["pdf", "docx"], plugins: [{ name: "figma" }], slash_commands: ["review", "pdf"] }));
  at(70, () => emit({ type: "rate_limit_event", rate_limit_info: { status: "allowed", unifiedWindows: { five_hour: { utilization: 0.18, resetsAt: Math.floor(Date.now() / 1000) + 7200 }, seven_day: { utilization: 0.3, resetsAt: Math.floor(Date.now() / 1000) + 86400 * 3 } } } }));
  stream(120, ["Let me look at ", "how this works."], "thinking");
  at(300, () => { emit({ type: "assistant", message: { content: [{ type: "thinking", thinking: "", signature: "x" }], usage: { input_tokens: 5, cache_read_input_tokens: 18000, cache_creation_input_tokens: 200 } } }); demoEv(id, { type: "content_block_stop", index: 0 }); });
  if (p.includes("perm")) {
    emit_after(at, emit, 400, { type: "assistant", message: { content: [{ type: "tool_use", id: "tw1", name: "Write", input: { file_path: DEMO_ROOT + "/notes.txt", content: "hello\n" } }] } });
    at(500, () => ask("req-perm-" + Date.now(), "Write", { file_path: DEMO_ROOT + "/notes.txt", content: "hello\n" }, (r) => {
      const ok = r.behavior === "allow";
      emit({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "tw1", is_error: !ok, content: ok ? "File created successfully" : "Permission denied by user" }] } });
      emit({ type: "assistant", message: { content: [{ type: "text", text: ok ? "Created notes.txt." : "Okay, I did not write the file." }] } }); finish(60);
    }));
  } else if (p.includes("ask many")) {
    at(400, () => ask("req-ask-" + Date.now(), "AskUserQuestion", { questions: [
      { question: "Which database should the new service use?", header: "Database", multiSelect: false, options: [{ label: "PostgreSQL", description: "Relational, strong consistency; matches the main app", preview: "DATABASE_URL=postgres://localhost/app" }, { label: "SQLite", description: "Single file, zero setup; fine for small loads", preview: "DATABASE_URL=sqlite:///data/app.db" }, { label: "MongoDB", description: "Document store; flexible schema" }] },
      { question: "Which parts should get tests?", header: "Tests", multiSelect: true, options: [{ label: "API routes", description: "Request/response contract" }, { label: "Services", description: "Business rules" }, { label: "Database layer", description: "Queries and migrations" }] },
      { question: "How should errors be reported?", header: "Errors", multiSelect: false, options: [{ label: "JSON problem details", description: "RFC 9457 shape" }, { label: "Plain message", description: "{ error: string }" }] },
    ] }, (r) => {
      const ans = Object.entries(r.updatedInput?.answers ?? {}).map(([q, a]) => q.split(" ")[1] + "=" + a).join("; ");
      emit({ type: "assistant", message: { content: [{ type: "text", text: "Got it: " + ans + "." }] } }); finish(60);
    }));
  } else if (p.includes("ask me")) {
    at(400, () => ask("req-ask-" + Date.now(), "AskUserQuestion", { questions: [{ question: "Tabs or spaces?", header: "Indent", multiSelect: false, options: [{ label: "Tabs", description: "Use tab characters" }, { label: "Spaces", description: "Use spaces" }] }] }, (r) => {
      const ans = Object.values(r.updatedInput?.answers ?? {}).join(", ");
      emit({ type: "assistant", message: { content: [{ type: "text", text: "You chose " + ans + "." }] } }); finish(60);
    }));
  } else if (p.includes("plan it")) {
    at(400, () => ask("req-plan-" + Date.now(), "ExitPlanMode", { plan: "# Plan\n\n1. Add `subtract` to `calc.py`\n2. Add a test\n\n```python\ndef subtract(a, b):\n    return a - b\n```" }, (r) => {
      emit({ type: "assistant", message: { content: [{ type: "text", text: r.behavior === "allow" ? "Plan approved, starting." : "Revising: " + (r.message ?? "") }] } }); finish(60);
    }));
  } else if (p.includes("parallel")) {
    const k = String(Date.now() % 100000);
    // two sub-agents started in the same message, running at the same time
    at(400, () => emit({ type: "assistant", message: { content: [{ type: "tool_use", id: "pa1" + k, name: "Agent", input: { description: "Scan the backend", subagent_type: "Explore", prompt: "scan" } }, { type: "tool_use", id: "pa2" + k, name: "Agent", input: { description: "Scan the frontend", subagent_type: "Explore", prompt: "scan" } }] } }));
    at(450, () => { emit({ type: "system", subtype: "task_started", task_id: "pt1" + k, tool_use_id: "pa1" + k, description: "Scan the backend", subagent_type: "Explore" }); emit({ type: "system", subtype: "task_started", task_id: "pt2" + k, tool_use_id: "pa2" + k, description: "Scan the frontend", subagent_type: "Explore" }); });
    at(700, () => { emit({ type: "assistant", parent_tool_use_id: "pa1" + k, message: { content: [{ type: "tool_use", id: "pb1" + k, name: "Grep", input: { pattern: "Order", path: "app" } }] } }); emit({ type: "assistant", parent_tool_use_id: "pa2" + k, message: { content: [{ type: "tool_use", id: "pb2" + k, name: "Glob", input: { pattern: "src/**/*.ts" } }] } }); });
    at(900, () => { emit({ type: "system", subtype: "task_progress", task_id: "pt1" + k, tool_use_id: "pa1" + k, usage: { total_tokens: 4000, tool_uses: 1, duration_ms: 400 }, last_tool_name: "Grep" }); emit({ type: "system", subtype: "task_progress", task_id: "pt2" + k, tool_use_id: "pa2" + k, usage: { total_tokens: 3000, tool_uses: 1, duration_ms: 400 }, last_tool_name: "Glob" }); });
    if (!p.includes("hang")) {
      at(1500, () => { for (const [t, u] of [["pt1" + k, "pa1" + k], ["pt2" + k, "pa2" + k]]) { emit({ type: "system", subtype: "task_notification", task_id: t, tool_use_id: u, status: "completed", summary: "done" }); emit({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: u, content: "done " + t }] } }); } });
      at(1700, () => { emit({ type: "assistant", message: { content: [{ type: "text", text: "Both scans finished." }] } }); finish(60); });
    }
  } else if (p.includes("sleep")) {
    const parts = ['{"command":"sleep 4 ', '&& echo hi","descri', 'ption":"Sleep then echo"}'];
    at(400, () => demoEv(id, { type: "content_block_start", index: 0, content_block: { type: "tool_use", id: "tbash", name: "Bash" } }));
    parts.forEach((x, i) => at(450 + 120 * i, () => demoEv(id, { type: "content_block_delta", index: 0, delta: { type: "input_json_delta", partial_json: x } })));
    at(900, () => { demoEv(id, { type: "content_block_stop", index: 0 }); emit({ type: "assistant", message: { content: [{ type: "tool_use", id: "tbash", name: "Bash", input: { command: "sleep 4 && echo hi", description: "Sleep then echo" } }] } }); });
    at(4900, () => { emit({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "tbash", content: "hi" }] } }); emit({ type: "assistant", message: { content: [{ type: "text", text: "The command printed hi." }] } }); finish(60); });
  } else if (p.includes("erd")) {
    const md = "The checkout schema:\n\n```mermaid\nerDiagram\n  CUSTOMER ||--o{ ORDER : places\n  ORDER ||--|{ LINE_ITEM : contains\n  PRODUCT ||--o{ LINE_ITEM : \"ordered in\"\n  CUSTOMER { int id PK\n string email\n string name }\n  ORDER { int id PK\n int customer_id FK\n date placed_at }\n  PRODUCT { int id PK\n string sku\n decimal price }\n  LINE_ITEM { int order_id FK\n int product_id FK\n int qty }\n```";
    stream(320, [md.slice(0, 20), md.slice(20)]); at(700, () => emit({ type: "assistant", message: { content: [{ type: "text", text: md }] } })); finish(900);
  } else if (p.includes("diagram")) {
    const md = "Here is the flow:\n\n```mermaid\nflowchart LR\n  A[Prompt] --> B{Permission?}\n  B -->|allow| C[Run tool]\n  B -->|deny| D[Explain]\n```";
    stream(320, [md.slice(0, 20), md.slice(20)]); at(700, () => emit({ type: "assistant", message: { content: [{ type: "text", text: md }] } })); finish(900);
  } else if (p.includes("html")) {
    const md = "A tiny page:\n\n```html\n<div style=\"font:20px sans-serif;padding:20px\"><b>Hello</b> from Claude</div>\n```";
    stream(320, [md.slice(0, 20), md.slice(20)]); at(700, () => emit({ type: "assistant", message: { content: [{ type: "text", text: md }] } })); finish(900);
  } else if (p.includes("decide")) {
    const md = "I checked the pricing columns.\n\nDoes commission need an applied and an approved value, like the rate?\n- No: keep JF_COMMISSION_PCT and JF_COMMISSION_MIN as single columns (D13 unchanged).\n- Yes: store them per stage with the price, which adds two columns to JFACILITY_PRICE.";
    stream(300, [md.slice(0, 40), md.slice(40)]); at(600, () => emit({ type: "assistant", message: { content: [{ type: "text", text: md }] } })); finish(700);
  } else if (p.includes("long reply")) {
    const md = Array.from({ length: 60 }, (_, i) => `Paragraph ${i + 1}: the reply keeps streaming so the chat grows while you read.`).join("\n\n");
    const parts = Array.from({ length: 30 }, (_, i) => md.slice(Math.floor(md.length * i / 30), Math.floor(md.length * (i + 1) / 30)));
    stream(300, parts); at(300 + 30 * 110 + 200, () => emit({ type: "assistant", message: { content: [{ type: "text", text: md }] } })); finish(300 + 30 * 110 + 400);
  } else if (p.includes("table")) {
    const md = "Here is a comparison:\n\n| Tool | Speed | Notes |\n|---|:-:|--:|\n| Tern | fast | light |\n| Other | slow | heavy |\n\n```ts\nconst x = 1;\n```";
    stream(320, [md.slice(0, 20), md.slice(20, 60), md.slice(60)]); at(700, () => emit({ type: "assistant", message: { content: [{ type: "text", text: md }] } })); finish(900);
  } else if (p.includes("agent")) {
    const tid = "ag1";
    at(400, () => emit({ type: "assistant", message: { content: [{ type: "tool_use", id: tid, name: "Agent", input: { description: "Count files in folder", subagent_type: "general-purpose", prompt: "count" } }] } }));
    at(450, () => emit({ type: "system", subtype: "task_started", task_id: "a1", tool_use_id: tid, description: "Count files in folder", subagent_type: "general-purpose", is_backgrounded: false }));
    at(700, () => { emit({ type: "assistant", parent_tool_use_id: tid, message: { content: [{ type: "tool_use", id: "tb1", name: "Bash", input: { command: "ls | wc -l", description: "Count files" } }] } }); emit({ type: "system", subtype: "task_progress", task_id: "a1", tool_use_id: tid, usage: { total_tokens: 12100, tool_uses: 1, duration_ms: 900 }, last_tool_name: "Bash" }); });
    at(950, () => { emit({ type: "user", parent_tool_use_id: tid, message: { content: [{ type: "tool_result", tool_use_id: "tb1", content: "2", is_error: false }] } }); emit({ type: "assistant", parent_tool_use_id: tid, message: { content: [{ type: "text", text: "There are 2 files." }] } }); });
    at(1150, () => { emit({ type: "system", subtype: "task_notification", task_id: "a1", tool_use_id: tid, status: "completed", summary: "There are 2 files." }); emit({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: tid, content: "There are 2 files." }] } }); });
    stream(1250, ["The ", "agent ", "found 2 files."]); at(1550, () => emit({ type: "assistant", message: { content: [{ type: "text", text: "The agent found 2 files." }] } })); finish(1700);
  } else {
    const first = `I'll look at that: "${prompt}".`;
    stream(320, [first.slice(0, 8), first.slice(8, 16), first.slice(16)]);
    at(650, () => emit({ type: "assistant", message: { content: [{ type: "text", text: first }] } }));
    at(800, () => emit({ type: "assistant", message: { content: [{ type: "tool_use", id: "t1", name: "Read", input: { file_path: `${DEMO_ROOT}/app/Services/CheckoutService.php` } }] } }));
    at(1000, () => emit({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1", content: "<?php\nclass CheckoutService {}\n" }] } }));
    const last = "Done. This is a demo reply from the in-browser mock.";
    stream(1050, [last.slice(0, 12), last.slice(12, 30), last.slice(30)]);
    at(1400, () => emit({ type: "assistant", message: { content: [{ type: "text", text: last }] } }));
    finish(1600);
  }
}
function emit_after(at: (ms: number, f: () => void) => void, emit: (o: object) => void, ms: number, o: object) { at(ms, () => emit(o)); }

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
  claudeStart: (a: { id: string; cwd: string; resume?: string; mode?: string; model?: string; effort?: string; fork?: boolean; suggest?: boolean; addDirs?: string[]; chrome?: boolean; engine?: string; tap?: boolean }): Promise<void> =>
    inTauri ? invoke("claude_start", { ...a, addDirs: a.addDirs?.length ? a.addDirs : null, chrome: a.chrome ?? null, resume: a.resume ?? null, model: a.model ?? null, effort: a.effort ?? null, fork: a.fork ?? null, suggest: a.suggest ?? null, engine: a.engine ?? null, tap: a.tap ?? null }) : demoStart(a.id, a.engine),
  /** CLI engine: keys typed into the real CLI screen (the drawer), and its size. */
  clieKeys: (id: string, data: string): Promise<void> => (inTauri ? invoke("clieng_keys", { id, data }) : (demoCliKeys(id, data), Promise.resolve())),
  clieResize: (id: string, cols: number, rows: number): Promise<void> => (inTauri ? invoke("clieng_resize", { id, cols, rows }) : Promise.resolve()),
  claudeWrite: (id: string, line: string): Promise<void> => (inTauri ? invoke("claude_write", { id, line }) : demoWrite(id, line)),
  shellExec: (cwd: string, cmd: string): Promise<string> => (inTauri ? invoke("shell_exec", { cwd, cmd }) : Promise.resolve(`$ ${cmd}\n(demo) ran in ${cwd}`)),
  readImage: (path: string): Promise<string> => (inTauri ? invoke("read_image", { path }) : Promise.reject("demo")),
  claudeRewind: (root: string, id: string, keep: number): Promise<string> => (inTauri ? invoke("claude_rewind", { root, id, keep }) : Promise.resolve("demo-rewound-" + id)),
  /** macOS Dictation into the focused field (the app window has no working web speech engine). */
  startDictation: (): Promise<void> => (inTauri ? invoke("start_dictation") : Promise.reject("not in the app")),
  homeDir: (): Promise<string> => (inTauri ? invoke("home_dir") : Promise.resolve("/Users/demo")),
  claudeSlash: (root: string): Promise<Slash[]> => (inTauri ? invoke("claude_slash", { root }) : Promise.resolve([
    { name: "review", desc: "Review the current changes", source: "project" }, { name: "pdf", desc: "Read and edit PDFs", source: "skill" }])),
  claudeHistory: (root: string): Promise<Hist[]> => (inTauri ? invoke("claude_history", { root }) : Promise.resolve([
    { id: "demo-old-1", title: "fix the cart drawer count", mtime: Math.floor(Date.now() / 1000) - 7200, turns: 4, branch: "main" },
    { id: "demo-old-2", title: "add idempotency key to checkout", mtime: Math.floor(Date.now() / 1000) - 90000, turns: 9, branch: "feature/checkout" },
    { id: "demo-old-3", title: "migrate ranker to async", mtime: Math.floor(Date.now() / 1000) - 86400 * 12, turns: 2, branch: "" }])),
  claudeTranscript: (root: string, id: string): Promise<string[]> => (inTauri ? invoke("claude_transcript", { root, id }) : Promise.resolve([
    JSON.stringify({ type: "user", message: { role: "user", content: "fix the cart drawer count" } }),
    JSON.stringify({ type: "assistant", message: { id: "dm1", model: "claude-opus-5-5", usage: { input_tokens: 12, output_tokens: 80, cache_read_input_tokens: 18000, cache_creation_input_tokens: 2000 }, content: [{ type: "tool_use", id: "dt1", name: "Read", input: { file_path: root + "/resources/js/cart.ts" } }] } }),
    JSON.stringify({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "dt1", content: "export const count = 0;" }] } }),
    JSON.stringify({ type: "assistant", message: { id: "dm2", model: "claude-opus-5-5", usage: { input_tokens: 4, output_tokens: 40, cache_read_input_tokens: 20000, cache_creation_input_tokens: 100 }, content: [{ type: "text", text: "Done: the drawer now shows the **item count**." }] } })])),
  // WKWebView blocks window.open; links must go through the opener plugin.
  openUrl: (url: string): Promise<void> => (inTauri ? openUrl(url) : (window.open(url, "_blank"), Promise.resolve())),
  claudeStop: (id: string): Promise<void> => (inTauri ? invoke("claude_stop", { id }) : (demoStop(id), Promise.resolve())),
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
