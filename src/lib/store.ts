import { create } from "zustand";
import { EditorState, Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { api, Entry, ProjectInfo, Toolchain, Mem } from "./api";
import { baseExtensions, kindOf, languageFor } from "./editor";
import { buildKeymap, parseJetBrainsKeymap, resolveChain, USER_KEYMAP_XML, Action } from "./keymap";
import { Msg, Ev, parse } from "./claude";
import { ConvoFields, Status, blankConvo, reduce, resolveCard } from "./session";
import { RunTask, parallelFor } from "./tasks";
import { make as makeTerm, note as termNote, hooks as termHooks, tail as termTail } from "./terms";
import { lspExtensionFor, setDisplayHook, stopServers, hasServers } from "./lsp";

export interface Tab { path: string; dirty: boolean }
export type { Status };
export interface Session extends ConvoFields {
  id: string; title: string; unread: boolean; mode: string; wt?: Worktree; cwd?: string;
  modelPref?: string; effort?: string; addDirs?: string[]; color?: string; queue?: string[]; fork?: boolean; restart?: boolean;
  /** "cli": the real interactive claude runs hidden behind this chat (see clieng.rs); otherwise `claude -p` (stream). */
  engine?: "cli"; /** the real CLI screen is showing: "auto" = the engine opened it for a dialog of the CLI's own (closes when the CLI goes on), "manual" = you opened it */ cliTerm?: "auto" | "manual"; /** why the engine opened it */ cliWhy?: string;
  /** the CLI waits for an answer only it can take (shown as a card with "Answer in CLI") */ cliWait?: string;
  /** a mode chosen during a turn: the CLI restarts in it when the turn ends (the chip shows both) */ pendingMode?: string;
}
export interface Worktree { path: string; branch: string; base: string; baseSha: string; merged?: boolean }
/** Claude pane layouts: one, two side by side, two stacked, three (two on top, one below), four (2×2). */
export type Split = "1" | "2c" | "2r" | "3" | "4";
export const SPLIT_N: Record<Split, number> = { "1": 1, "2c": 2, "2r": 2, "3": 3, "4": 4 };
/** Where a session's Claude process runs: its worktree, else a folder chosen for the session, else the project root. */
export const cwdOf = (p: { root: string }, s?: Session) => s?.wt?.path ?? s?.cwd ?? p.root;
export const cleanPath = (r: string) => (r.length > 1 ? r.replace(/\/+$/, "") : r);
/** The sessions shown right now, in pane order (the focused one first if nothing was arranged yet). */
export function paneIds(p: Project): string[] {
  const ids = (p.panes ?? []).filter((id) => p.sessions.some((x) => x.id === id));
  if (ids.length) return ids.slice(0, SPLIT_N[p.split ?? "1"]);
  const a = p.activeSession ?? p.sessions[0]?.id; return a ? [a] : [];
}
export interface TermTab { id: string; title: string; run?: boolean }
export type RunStatus = "queued" | "running" | "ok" | "fail" | "stopped" | "skipped";
export interface RunRec { id: string; projectId: string; title: string; cmd: string; heavy: boolean; status: RunStatus; code?: number | null; after?: string; stopping?: boolean }
export interface Restore { tabs: string[]; active?: string; expanded: string[] }
export interface Project {
  id: string; name: string; root: string; color: string;
  tabs: Tab[]; active?: string; expanded: Record<string, boolean>; dirs: Record<string, Entry[]>;
  git: Record<string, string>; touched: string[]; branch?: string;
  selDir?: string; webBuild?: string; javaHome?: string; androidHome?: string; sessions: Session[]; activeSession?: string; terms: TermTab[]; activeTerm?: string;
  restore?: Restore; asleep?: boolean; lastActive: number; split: Split; panes: string[];
}
export type Overlay = null | "search" | "switcher" | "commit" | "settings" | "run";
export type Center = "editor" | "review";
export interface Settings { claudeEngine?: "stream" | "cli"; /** CLI engine: read the answer as it streams (local proxy) */ cliLive?: boolean; theme: "dark" | "light"; fontSize: number; formatOnSave: boolean; claudeMode: string; copyOnSelect: boolean; autoSave: boolean; buildMode: "auto" | "low" | "fast"; parallelBuilds: "auto" | "on" | "off"; javaHome: string; androidHome: string; model: string; effort: string; keepWarmMin: number; suggestPrompts: boolean; showThinking: boolean; chatSize: number; vimInput: boolean; chrome: boolean; uiZoom: number; chatFont: "sans" | "serif" | "mono" }
export interface Layout { tree: number; claude: number; term: number; claudeDock: "side" | "bottom"; claudeH: number; claudeOpen: boolean; claudeMax: boolean; treeOpen?: boolean }

interface S {
  projects: Project[]; activeId?: string; overlay: Overlay; searchTab: string; searchQ: string; searchScope: string; center: Center;
  rate?: { five?: { used: number; resets: number }; week?: { used: number; resets: number } };
  runs: Record<string, RunRec>; runInfo: Record<string, { info: ProjectInfo; tc: Toolchain }>; mem?: Mem;
  runTask: (t: RunTask, opts?: { after?: string }) => string; stopRun: (id: string) => void; rerunRun: (id: string) => void;
  refreshRun: () => Promise<void>; setWebBuild: (script: string) => void; runExit: (id: string, code: number | null) => void;
  drafts: Record<string, string>; setDraft: (key: string, text: string) => void;
  showTree: boolean; showClaude: boolean; showTerm: boolean; keymap: Action[]; keymapSource: string;
  cursor: { line: number; col: number }; toast?: string; settings: Settings; layout: Layout;
  nav: { stack: string[]; idx: number };
  addProject: (root: string) => Promise<void>; setActive: (id: string) => Promise<void>; closeProject: (id: string) => void;
  toggleDir: (path: string) => Promise<void>; reveal: (path: string) => Promise<void>; openFile: (path: string, at?: { line: number; col?: number }, fromNav?: boolean) => Promise<void>; closeTab: (path: string) => void; closeOtherTabs: (path: string) => void;
  autoSave: (path: string) => void; flushSaves: () => Promise<void>;
  save: () => Promise<void>; reformat: () => Promise<void>; refreshGit: (id?: string) => Promise<void>; reloadClean: (id: string) => Promise<void>;
  navBack: (d: -1 | 1) => void;
  newSession: () => string; setSession: (id: string) => void; send: (text: string, sid?: string, opts?: { images?: string[] }) => Promise<void>; stop: (sid?: string) => void;
  setModel: (sid: string, alias: string) => void; setEngine: (sid: string, engine: "cli" | "stream") => void; showCliTerm: (sid: string, on: boolean) => void; setEffort: (sid: string, effort: string) => void;
  answerCard: (sid: string, id: string, a: { decision?: "allow" | "allowAlways" | "deny"; note?: string; answers?: Record<string, string> }) => Promise<void>;
  unqueue: (sid: string, i: number) => void; renameSession: (sid: string, title: string) => void; dismissSuggestion: (sid: string) => void; setSuggestion: (sid: string, text: string) => void; forkSession: (sid: string) => void;
  backgroundTool: (sid: string, toolUseId: string) => Promise<void>; sendNow: (sid: string, text: string) => Promise<void>; stopTask: (sid: string, taskId: string) => Promise<void>;
  restartSession: (sid: string) => void; continueInTerminal: (sid: string) => void; addDir: (sid: string, dir: string) => void; setColor: (sid: string, c?: string) => void;
  rewindSession: (sid: string, msgIndex: number, files: boolean) => Promise<void>;
  runShellInChat: (sid: string, cmd: string) => Promise<void>;
  setSessionCwd: (sid: string, cwd?: string) => void; setSplit: (s: Split) => void; swapPanes: (i: number, j: number) => void; showInPane: (index: number, sid: string) => void;
  newWorktreeSession: (name?: string) => Promise<string>; wtMerge: (sid: string) => Promise<void>; wtDiscard: (sid: string) => Promise<void>;
  restoreCheckpoint: (sid: string, idx: number) => Promise<void>; askFix: (runId: string) => Promise<void>;
  setSessionMode: (mode: string, sid?: string) => void; closeSession: (id: string) => void; resumeSession: (cliId: string, title: string, msgs: Msg[], cwd?: string) => void;
  openTerm: () => void; closeTerm: (id: string) => void; setTerm: (id: string) => void;
  setOverlay: (o: Overlay, tab?: string, q?: string, scope?: string) => void; selectDir: (path?: string) => void; setCenter: (c: Center) => void; flash: (t: string) => void;
  setSettings: (s: Partial<Settings>) => void; setProjectEnv: (id: string, e: { javaHome?: string; androidHome?: string }) => void; setLayout: (l: Partial<Layout>) => void; loadKeymap: () => Promise<void>;
}

const COLORS = ["#7aa2ff", "#5fd3a8", "#f2b66d", "#b794f6", "#f08aa0", "#5fd3d0"];
const uid = () => Math.random().toString(36).slice(2, 10);
const KEY = "tern.projects.v2", SKEY = "tern.settings.v1", LKEY = "tern.layout.v1";
const SLEEP_MS = 10 * 60 * 1000;

// Editor documents live outside React state; only the active project has a mounted view.
export const docs = new Map<string, EditorState>();
export const viewRef: { view: EditorView | null } = { view: null };
export function makeState(path: string, text: string, extra: Extension[] = [], sel?: number): EditorState {
  return EditorState.create({ doc: text, selection: sel !== undefined ? { anchor: Math.min(sel, text.length) } : undefined, extensions: [baseExtensions(), languageFor(kindOf(path)), ...extra] });
}
export async function buildState(root: string, path: string, text: string, sel?: number): Promise<EditorState> {
  const ext = await lspExtensionFor(root, path).catch(() => null);
  return makeState(path, text, ext ? [ext] : [], sel);
}

const userOverrides = parseJetBrainsKeymap(USER_KEYMAP_XML);
const blank = (root: string, i: number): Project => ({
  id: uid(), name: root.split("/").filter(Boolean).pop() ?? root, root, color: COLORS[i % COLORS.length],
  tabs: [], expanded: {}, dirs: {}, git: {}, touched: [], sessions: [], terms: [], lastActive: Date.now(), split: "1", panes: [],
});
const readJSON = <T,>(k: string, d: T): T => { try { return { ...d, ...JSON.parse(localStorage.getItem(k) ?? "null") }; } catch { return d; } };

function load(): { projects: Project[]; activeId?: string } {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (raw?.projects) {
      const projects: Project[] = raw.projects.map((p: Project & { restoreTabs?: Restore }) => ({
        ...p, root: cleanPath(p.root), split: p.split ?? "1", panes: p.panes ?? [], dirs: {}, git: {}, touched: [], tabs: [], active: undefined, expanded: {}, terms: [], activeTerm: undefined, lastActive: Date.now(),
        restore: p.restoreTabs,
        sessions: (p.sessions ?? []).map((s) => ({ ...s, status: s.status === "working" ? "idle" : s.status, msgs: s.msgs.slice(-200) })),
      }));
      return { projects, activeId: raw.activeId };
    }
  } catch { /* ignore */ }
  return { projects: [] };
}
const initial = load();
const settings0: Settings = { theme: "dark", fontSize: 14, formatOnSave: false, claudeMode: "acceptEdits", copyOnSelect: true, autoSave: true, buildMode: "auto", parallelBuilds: "auto", javaHome: "", androidHome: "", model: "", effort: "", keepWarmMin: 4, suggestPrompts: true, showThinking: true, chatSize: 14, vimInput: false, chrome: false, uiZoom: 1.1, chatFont: "sans", ...readJSON<Partial<Settings>>(SKEY, {}) };
const layout0: Layout = { tree: 264, claude: 460, term: 240, claudeDock: "side", claudeH: 300, claudeOpen: false, claudeMax: false, ...readJSON<Partial<Layout>>(LKEY, {}) };
export function applyTheme(s: Settings) {
  if ((window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__) import("@tauri-apps/api/webview").then((m) => m.getCurrentWebview().setZoom(s.uiZoom || 1)).catch(() => {});
  document.documentElement.dataset.theme = s.theme;
  document.documentElement.style.setProperty("--code-size", s.fontSize + "px");
  document.documentElement.style.setProperty("--chat-size", (s.chatSize || 14) + "px");
  document.documentElement.style.setProperty("--chat-font", s.chatFont === "mono" ? "var(--mono)" : s.chatFont === "serif" ? '"New York", "Iowan Old Style", Georgia, serif' : '-apple-system, "SF Pro Text", "Inter", system-ui, sans-serif');
}
applyTheme(settings0);

const pendingBefore = new Map<string, string>();

// ---- Claude process manager: one long-lived `claude` per session (stdin = stream-json), stopped when idle, resumed on demand
const live = new Set<string>();           // sessions whose process is running
const touchedAt = new Map<string, number>(); // last activity, for the idle reaper
const intentionalStop = new Set<string>();
const projOf = (sid: string) => useStore.getState().projects.find((p) => p.sessions.some((x) => x.id === sid));
const sessOf = (sid: string) => projOf(sid)?.sessions.find((x) => x.id === sid);
function mapSession(sid: string, f: (x: Session) => Partial<Session>) {
  useStore.setState((s) => ({ projects: s.projects.map((p) => (p.sessions.some((x) => x.id === sid) ? { ...p, sessions: p.sessions.map((x) => (x.id === sid ? { ...x, ...f(x) } : x)) } : p)) }));
}
// text/thinking deltas are coalesced (~every 40 ms) so a fast stream does not re-render the app per token
const pend = new Map<string, { text: string; thinking: string }>(); let flushTimer: ReturnType<typeof setTimeout> | undefined;
function flushDeltas(sid?: string) {
  for (const [id, d] of [...pend]) {
    if (sid && id !== sid) continue; pend.delete(id);
    if (d.thinking) mapSession(id, (x) => reduce(x, { t: "delta", block: "thinking", text: d.thinking }));
    if (d.text) mapSession(id, (x) => reduce(x, { t: "delta", block: "text", text: d.text }));
  }
}
function queueDelta(sid: string, block: "text" | "thinking", text: string) {
  const d = pend.get(sid) ?? { text: "", thinking: "" }; d[block] += text; pend.set(sid, d);
  if (!flushTimer) flushTimer = setTimeout(() => { flushTimer = undefined; flushDeltas(); }, 40);
}
const rid = () => Math.random().toString(36).slice(2) + Date.now().toString(36);
const control = (request: Record<string, unknown>) => ({ type: "control_request", request_id: rid(), request });
const toBlocks = (text: string, images?: string[]) => images?.length
  ? [...images.map((u) => { const m = /^data:([^;]+);base64,(.*)$/.exec(u); return { type: "image", source: { type: "base64", media_type: m?.[1] ?? "image/png", data: m?.[2] ?? "" } }; }), { type: "text", text }]
  : text;

const starting = new Map<string, Promise<void>>(); // one start per session, even when warm-up and a send race
async function ensureLive(sid: string) {
  if (live.has(sid)) return;
  const pend = starting.get(sid); if (pend) return pend;
  const run = startLive(sid).finally(() => starting.delete(sid)); starting.set(sid, run); return run;
}
/** Start Claude ahead of the first message (when you click into the box), so MCP servers and claude.ai connectors such as Claude Docs are connected by the time you send. */
export function warmSession(sid: string) { if (live.has(sid) || starting.has(sid)) return; touchedAt.set(sid, Date.now()); ensureLive(sid).catch(() => {}); }
async function startLive(sid: string) {
  const st = useStore.getState(); const p = projOf(sid); const s = sessOf(sid); if (!p || !s) throw new Error("session not found");
  await api.claudeStart({ id: sid, cwd: cwdOf(p, s), resume: s.cliId, mode: s.mode, model: s.modelPref, effort: s.effort, fork: s.fork, suggest: st.settings.suggestPrompts, addDirs: s.addDirs, chrome: st.settings.chrome, engine: s.engine, tap: st.settings.cliLive !== false });
  live.add(sid); mapSession(sid, () => ({ fork: false, lastTotal: 0, restart: false }));
}
async function writeLine(sid: string, obj: unknown) {
  touchedAt.set(sid, Date.now());
  await ensureLive(sid);
  try { await api.claudeWrite(sid, JSON.stringify(obj)); }
  catch { live.delete(sid); await ensureLive(sid); await api.claudeWrite(sid, JSON.stringify(obj)); } // the process was gone: start it again (--resume) and retry once
}

/** What is kept across restarts: enough to read the conversation, without megabytes of tool output or pasted images. */
function slimMsgs(msgs: Msg[]): Msg[] {
  return msgs.map((m): Msg => {
    if (m.kind === "tool") return { ...m, input: undefined, t0: undefined, open: undefined, result: m.result?.slice(0, 1500), kids: m.kids && slimMsgs(m.kids).slice(-30) };
    if (m.kind === "user") return { ...m, images: undefined };
    if (m.kind === "text" || m.kind === "thinking") return { ...m, open: undefined, streaming: undefined, ...(m.kind === "thinking" ? { text: m.text.slice(0, 4000), t0: undefined } : {}) } as Msg;
    return m;
  });
}
function setRun(id: string, f: Partial<RunRec>) {
  useStore.setState((st) => (st.runs[id] ? { runs: { ...st.runs, [id]: { ...st.runs[id], ...f } } } : {}));
}
/** Start every queued run that may start now: its dependency finished OK, and a heavy build has the machine to itself (or RAM allows parallel). */
function schedule() {
  for (const q of Object.values(useStore.getState().runs)) {
    if (q.status !== "queued") continue;
    const st = useStore.getState(); const r = st.runs[q.id]; if (r.status !== "queued") continue;
    if (r.after) {
      const d = st.runs[r.after];
      if (d && (d.status === "queued" || d.status === "running")) continue;
      if (!d || d.status !== "ok") { setRun(r.id, { status: "skipped" }); termNote(r.id, `Skipped: "${d?.title ?? "the previous step"}" did not finish successfully`); continue; }
    }
    const proj = st.projects.find((p) => p.id === r.projectId); if (!proj) continue;
    if (r.heavy) {
      const other = Object.values(st.runs).some((x) => x.id !== r.id && x.heavy && x.status === "running");
      const parallelOk = parallelFor(st.settings.parallelBuilds, st.runInfo[proj.root]?.tc.mem_gb ?? 0);
      if (other && (!parallelOk || (st.mem?.used_pct ?? 0) > 88)) continue; // wait: RAM is the bottleneck on small Macs
    }
    void startRun(r.id);
  }
  syncMemPoll();
}
async function startRun(id: string) {
  setRun(id, { status: "running" });
  const st = useStore.getState(); const r = st.runs[id]; const proj = st.projects.find((p) => p.id === r.projectId);
  if (!proj) return;
  try {
    const env = await api.taskEnvironment(proj.root, proj.javaHome || st.settings.javaHome, proj.androidHome || st.settings.androidHome);
    await api.termOpen(id, proj.root, 110, 28, r.cmd, env);
  } catch (e) { termNote(id, String(e)); useStore.getState().runExit(id, 1); }
}
let memTimer: ReturnType<typeof setInterval> | undefined;
function syncMemPoll() {
  const active = Object.values(useStore.getState().runs).some((r) => r.status === "running" || r.status === "queued");
  if (active && !memTimer) {
    const tick = () => api.sysMemory().then((m) => { useStore.setState({ mem: m }); schedule(); }).catch(() => {});
    tick(); memTimer = setInterval(tick, 4000);
  } else if (!active && memTimer) { clearInterval(memTimer); memTimer = undefined; useStore.setState({ mem: undefined }); }
}
termHooks.copyOnSelect = () => useStore.getState().settings.copyOnSelect;
termHooks.copied = () => useStore.getState().flash("Copied");
termHooks.exit = (id, code) => useStore.getState().runExit(id, code);

const saveTimers = new Map<string, ReturnType<typeof setTimeout>>();
/** Write the latest editor state of `path` to disk; mark the tab clean only if nothing changed meanwhile. */
async function writeDoc(path: string) {
  const state = docs.get(path); if (!state) return;
  const st = useStore.getState();
  try { await api.writeFile(path, state.doc.toString()); }
  catch (e) { st.flash("Auto-save failed: " + String(e).slice(0, 100)); return; }
  if (docs.get(path) !== state) return; // edited again while writing; the next timer saves it
  useStore.setState((s) => ({ projects: s.projects.map((p) => ({ ...p, tabs: p.tabs.map((t) => (t.path === path ? { ...t, dirty: false } : t)) })) }));
  const owner = useStore.getState().projects.find((p) => p.tabs.some((t) => t.path === path) || path.startsWith(p.root + "/"));
  if (owner) void useStore.getState().refreshGit(owner.id);
}
export const useStore = create<S>((set, get) => {
  const cur = (): Project | undefined => get().projects.find((p) => p.id === get().activeId);
  const patch = (id: string, f: (p: Project) => Partial<Project>) =>
    set((s) => ({ projects: s.projects.map((p) => (p.id === id ? { ...p, ...f(p) } : p)) }));
  const patchSession = (pid: string, sid: string, f: (x: Session) => Partial<Session>) =>
    patch(pid, (p) => ({ sessions: p.sessions.map((x) => (x.id === sid ? { ...x, ...f(x) } : x)) }));

  const scrollTo = (path: string, at: { line: number; col?: number }) => setTimeout(() => {
    const v = viewRef.view, st = docs.get(path); if (!v || !st || get().projects.find((p) => p.id === get().activeId)?.active !== path) return;
    const line = st.doc.line(Math.max(1, Math.min(at.line, st.doc.lines)));
    const pos = Math.min(line.from + Math.max(0, (at.col ?? 1) - 1), line.to);
    v.dispatch({ selection: { anchor: pos }, effects: EditorView.scrollIntoView(pos, { y: "center" }) });
    v.focus();
  }, 80);

  return {
    projects: initial.projects, activeId: initial.activeId ?? initial.projects[0]?.id, overlay: null, searchTab: "all", searchQ: "", searchScope: "", center: "editor",
    runs: {}, runInfo: {},
    drafts: {}, setDraft: (key, text) => set((st) => ({ drafts: { ...st.drafts, [key]: text } })),
    showTree: layout0.treeOpen ?? true, showClaude: layout0.claudeOpen, showTerm: false, keymap: buildKeymap(userOverrides), keymapSource: "built-in defaults",
    cursor: { line: 1, col: 1 }, settings: settings0, layout: layout0, nav: { stack: [], idx: -1 },

    flash: (t) => { set({ toast: t }); setTimeout(() => get().toast === t && set({ toast: undefined }), 2400); },
    setOverlay: (overlay, tab = "all", q = "", scope = "") => set({ overlay, searchTab: tab, searchQ: q, searchScope: scope }),
    selectDir: (path) => { const p = cur(); if (p) patch(p.id, () => ({ selDir: path })); },
    setCenter: (center) => set({ center }),
    setProjectEnv: (id, e) => { patch(id, () => e); void get().refreshRun(); },
    setSettings: (s) => { const settings = { ...get().settings, ...s }; applyTheme(settings); set({ settings }); localStorage.setItem(SKEY, JSON.stringify(settings)); },
    setLayout: (l) => { const layout = { ...get().layout, ...l }; set({ layout }); localStorage.setItem(LKEY, JSON.stringify(layout)); },
    loadKeymap: async () => {
      const km = await api.jetbrainsKeymap();
      if (km) set({ keymap: buildKeymap(resolveChain(km.chain.map((c) => c[1]))), keymapSource: km.source });
    },

    addProject: async (root0) => {
      const root = cleanPath(root0);
      const ex = get().projects.find((p) => p.root === root);
      if (ex) return get().setActive(ex.id);
      const p = blank(root, get().projects.length);
      set((s) => ({ projects: [...s.projects, p], activeId: p.id }));
      const d = await api.listDir(root).catch(() => []);
      patch(p.id, () => ({ dirs: { [root]: d }, expanded: { [root]: true } }));
      await get().refreshGit(p.id);
    },
    setActive: async (id) => {
      const prev = cur();
      set({ activeId: id, center: "editor" });
      const p = get().projects.find((x) => x.id === id); if (!p) return;
      if (prev && prev.id !== id) patch(prev.id, () => ({ lastActive: Date.now() }));
      if (!p.dirs[p.root]) {
        const d = await api.listDir(p.root).catch(() => []);
        patch(id, (q) => ({ dirs: { ...q.dirs, [p.root]: d }, expanded: { ...q.expanded, [p.root]: true } }));
      }
      get().refreshGit(id);
      p.sessions.forEach((x) => x.unread && patchSession(id, x.id, () => ({ unread: false })));
      // wake: language servers were stopped while the project slept, so rebuild its editor states
      if (p.asleep) {
        patch(id, () => ({ asleep: false }));
        for (const t of p.tabs) {
          const old = docs.get(t.path); if (!old) continue;
          docs.set(t.path, await buildState(p.root, t.path, old.doc.toString(), old.selection.main.head));
        }
        const a = get().projects.find((x) => x.id === id)?.active; const st = a ? docs.get(a) : undefined;
        if (st && viewRef.view) viewRef.view.setState(st);
      }
      // restore tabs from the previous run
      const r = get().projects.find((x) => x.id === id)?.restore;
      if (r) {
        patch(id, () => ({ restore: undefined }));
        for (const d of r.expanded) {
          const list = await api.listDir(d).catch(() => null);
          if (list) patch(id, (q) => ({ dirs: { ...q.dirs, [d]: list }, expanded: { ...q.expanded, [d]: true } }));
        }
        for (const f of r.tabs) await get().openFile(f).catch(() => {});
        if (r.active && get().projects.find((x) => x.id === id)?.tabs.some((t) => t.path === r.active)) await get().openFile(r.active);
      }
    },
    closeProject: (id) => {
      const p = get().projects.find((x) => x.id === id);
      p?.tabs.forEach((t) => docs.delete(t.path));
      p?.terms.forEach((t) => api.termClose(t.id));
      if (p) stopServers(p.root);
      const rest = get().projects.filter((x) => x.id !== id);
      set({ projects: rest, activeId: get().activeId === id ? rest[0]?.id : get().activeId });
    },
    toggleDir: async (path) => {
      const p = cur(); if (!p) return;
      const open = !p.expanded[path];
      patch(p.id, (q) => ({ expanded: { ...q.expanded, [path]: open } }));
      if (open && !p.dirs[path]) {
        const d = await api.listDir(path).catch(() => []);
        patch(p.id, (q) => ({ dirs: { ...q.dirs, [path]: d } }));
      }
    },
    // JetBrains "Always Select Opened File": expand every folder above `path` so the tree can show it.
    reveal: async (path) => {
      const p = cur(); if (!p || !path.startsWith(p.root + "/")) return;
      const parts = path.slice(p.root.length + 1).split("/").slice(0, -1);
      let dir = p.root; const open: Record<string, boolean> = {}; const loaded: Record<string, any> = {};
      for (const part of parts) {
        dir = dir + "/" + part; open[dir] = true;
        if (!p.dirs[dir]) loaded[dir] = await api.listDir(dir).catch(() => []);
      }
      patch(p.id, (q) => ({ expanded: { ...q.expanded, ...open }, dirs: { ...q.dirs, ...loaded } }));
    },
    openFile: async (path, at, fromNav) => {
      const p = cur(); if (!p) return;
      set({ center: "editor" });
      if (get().layout.claudeMax) get().setLayout({ claudeMax: false }); // a file was asked for: leave Claude-full mode
      if (!docs.has(path)) {
        try { docs.set(path, await buildState(p.root, path, await api.readFile(path))); }
        catch (e) { return get().flash(String(e)); }
      }
      patch(p.id, (q) => ({ active: path, tabs: q.tabs.some((t) => t.path === path) ? q.tabs : [...q.tabs, { path, dirty: false }] }));
      if (!fromNav) {
        const { stack, idx } = get().nav;
        if (stack[idx] !== path) { const ns = [...stack.slice(0, idx + 1), path].slice(-100); set({ nav: { stack: ns, idx: ns.length - 1 } }); }
      }
      if (at) scrollTo(path, at);
    },
    navBack: (d) => {
      const { stack, idx } = get().nav; const n = idx + d;
      if (n < 0 || n >= stack.length) return;
      set({ nav: { stack, idx: n } });
      get().openFile(stack[n], undefined, true);
    },
    closeOtherTabs: (path) => {
      const p = cur(); if (!p) return;
      p.tabs.filter((t) => t.path !== path).forEach((t) => get().closeTab(t.path));
      void get().openFile(path);
    },
    closeTab: (path) => {
      const p = cur(); if (!p) return;
      if (p.tabs.find((t) => t.path === path)?.dirty && get().settings.autoSave) { clearTimeout(saveTimers.get(path)); void writeDoc(path); } // capture the text before the doc is dropped
      const i = p.tabs.findIndex((t) => t.path === path);
      const tabs = p.tabs.filter((t) => t.path !== path);
      docs.delete(path);
      patch(p.id, () => ({ tabs, active: p.active === path ? tabs[Math.min(i, tabs.length - 1)]?.path : p.active }));
    },
    // Auto-save: write a file ~0.7 s after its last edit; also on tab close, app blur and before a prompt goes to Claude.
    autoSave: (path) => {
      clearTimeout(saveTimers.get(path));
      saveTimers.set(path, setTimeout(() => { saveTimers.delete(path); void writeDoc(path); }, 700));
    },
    flushSaves: async () => {
      const st = get();
      await Promise.all(st.projects.flatMap((p) => p.tabs.filter((t) => t.dirty).map((t) => { clearTimeout(saveTimers.get(t.path)); saveTimers.delete(t.path); return writeDoc(t.path); })));
    },
    save: async () => {
      const p = cur(); const v = viewRef.view; if (!p?.active || !v) return;
      await api.writeFile(p.active, v.state.doc.toString());
      docs.set(p.active, v.state);
      patch(p.id, (q) => ({ tabs: q.tabs.map((t) => (t.path === q.active ? { ...t, dirty: false } : t)) }));
      if (get().settings.formatOnSave && (await api.formatterName(p.root, p.active))) return get().reformat();
      get().refreshGit(p.id);
      get().flash("Saved");
    },
    reformat: async () => {
      const p = cur(); const v = viewRef.view; if (!p?.active || !v) return;
      const path = p.active;
      await api.writeFile(path, v.state.doc.toString());
      try {
        if (!(await api.formatterName(p.root, path).catch(() => null))) get().flash("Setting up the formatter (first time only)…");
        const tool = await api.formatFile(p.root, path);
        const text = await api.readFile(path);
        const ns = await buildState(p.root, path, text, v.state.selection.main.head);
        docs.set(path, ns); v.setState(ns);
        patch(p.id, (q) => ({ tabs: q.tabs.map((t) => (t.path === path ? { ...t, dirty: false } : t)) }));
        get().flash(`Formatted with ${tool}`);
      } catch (e) { get().flash(String(e).slice(0, 140)); }
      get().refreshGit(p.id);
    },
    refreshGit: async (id) => {
      const p = get().projects.find((x) => x.id === (id ?? get().activeId)); if (!p) return;
      const [st, branch] = await Promise.all([api.gitStatus(p.root), api.gitBranch(p.root)]);
      patch(p.id, () => ({ git: Object.fromEntries(st.map((e) => [e.path, e.code])), branch: branch ?? undefined }));
    },
    reloadClean: async (id) => {
      const p = get().projects.find((x) => x.id === id); if (!p) return;
      for (const t of p.tabs) {
        if (t.dirty) continue;
        const text = await api.readFile(t.path).catch(() => null);
        const old = docs.get(t.path);
        if (text !== null && old && old.doc.toString() !== text) {
          const ns = await buildState(p.root, t.path, text, old.selection.main.head);
          docs.set(t.path, ns);
          if (id === get().activeId && get().projects.find((x) => x.id === id)?.active === t.path) viewRef.view?.setState(ns);
        }
      }
      for (const [dir] of Object.entries(p.dirs)) {
        const d = await api.listDir(dir).catch(() => null);
        if (d) patch(id, (q) => ({ dirs: { ...q.dirs, [dir]: d } }));
      }
    },

    newSession: () => {
      const p = cur(); if (!p) return "";
      const s: Session = { ...blankConvo(), id: uid(), title: `Session ${p.sessions.length + 1}`, unread: false, mode: get().settings.claudeMode, modelPref: get().settings.model || undefined, effort: get().settings.effort || undefined, engine: get().settings.claudeEngine === "stream" ? undefined : "cli" };
      patch(p.id, (q) => {
        const vis = paneIds(q), n = SPLIT_N[q.split];
        const at = Math.max(0, vis.indexOf(q.activeSession ?? ""));
        const panes = vis.length < n ? [...vis, s.id] : vis.map((id, i) => (i === at ? s.id : id)); // free slot: use it; otherwise take the focused pane
        return { sessions: [...q.sessions, s], activeSession: s.id, panes };
      });
      set({ showClaude: true });
      return s.id;
    },
    setSession: (sid) => {
      const p = cur(); if (!p) return;
      patch(p.id, (q) => {
        const vis = paneIds(q);
        if (vis.includes(sid)) return { activeSession: sid };
        const at = Math.max(0, vis.indexOf(q.activeSession ?? ""));
        return { activeSession: sid, panes: vis.length ? vis.map((id, i) => (i === at ? sid : id)) : [sid] }; // a tab that is not on screen takes the focused pane
      });
      patchSession(p.id, sid, () => ({ unread: false }));
    },
    setSessionCwd: (sid, cwd) => {
      const p = cur(); const s = p?.sessions.find((x) => x.id === sid); if (!p || !s || s.wt) return;
      const next = cwd && cleanPath(cwd) !== p.root ? cleanPath(cwd) : undefined;
      if (next === s.cwd) return;
      // Claude keeps a conversation per folder, so a different folder means a fresh conversation (the chat so far stays on screen)
      patchSession(p.id, sid, (x) => ({ cwd: next, cliId: undefined, msgs: x.cliId ? [...x.msgs, { kind: "text", text: `Working folder is now **${next ?? p.root}** — this starts a new Claude conversation there.` }] : x.msgs }));
      get().flash(`Claude now works in ${(next ?? p.root).split("/").pop()}`);
    },
    setSplit: (split) => {
      const p = cur(); if (!p) return;
      const n = SPLIT_N[split];
      let ids = paneIds(p).slice(0, n);
      for (const x of p.sessions) if (ids.length < n && !ids.includes(x.id)) ids.push(x.id);
      const made: Session[] = [];
      while (ids.length < n) { const x: Session = { ...blankConvo(), id: uid(), title: `Session ${p.sessions.length + made.length + 1}`, unread: false, mode: get().settings.claudeMode, modelPref: get().settings.model || undefined, effort: get().settings.effort || undefined, engine: get().settings.claudeEngine === "stream" ? undefined : "cli" }; made.push(x); ids.push(x.id); }
      patch(p.id, (q) => ({ split, panes: ids, sessions: [...q.sessions, ...made], activeSession: ids.includes(q.activeSession ?? "") ? q.activeSession : ids[0] }));
      const st = get(); if (n > 1) set({ showClaude: true });
      if (n > 1 && st.layout.claudeDock === "side" && p.tabs.length > 0 && !st.layout.claudeMax) st.setLayout({ claudeMax: true }); // room for the panes
    },
    swapPanes: (i, j) => {
      const p = cur(); if (!p || i === j) return;
      patch(p.id, (q) => { const ids = paneIds(q).slice(); if (i < 0 || j < 0 || i >= ids.length || j >= ids.length) return {}; [ids[i], ids[j]] = [ids[j], ids[i]]; return { panes: ids }; });
    },
    showInPane: (index, sid) => {
      const p = cur(); if (!p) return;
      patch(p.id, (q) => { const ids = paneIds(q).slice(); const old = ids.indexOf(sid); if (old >= 0) ids[old] = ids[index]; ids[index] = sid; return { panes: ids, activeSession: sid }; });
    },
    closeSession: (sid) => {
      const p = cur(); if (!p) return;
      if (live.has(sid)) { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); }
      const sessions = p.sessions.filter((x) => x.id !== sid);
      patch(p.id, (q) => {
        const n = SPLIT_N[q.split]; const ids = paneIds(q).filter((id) => id !== sid);
        for (const x of sessions) if (ids.length < n && !ids.includes(x.id)) ids.push(x.id); // a hidden session fills the gap
        const split: Split = ids.length >= n ? q.split : ids.length <= 1 ? "1" : ids.length === 2 ? (q.split === "2r" ? "2r" : "2c") : "3";
        return { sessions, panes: ids, split, activeSession: q.activeSession === sid || !ids.includes(q.activeSession ?? "") ? ids[0] : q.activeSession };
      });
    },
    // ---- Worktree sessions: the agent works in its own git worktree, so parallel sessions never touch each other's files.
    newWorktreeSession: async (name) => {
      const p = cur(); if (!p) return "";
      try {
        const w = await api.wtCreate(p.root, name || `session ${p.sessions.length + 1}`);
        const id = get().newSession();
        patchSession(p.id, id, () => ({ title: w.branch.replace(/^tern\//, "").slice(0, 24), wt: { path: w.path, branch: w.branch, base: w.base, baseSha: w.base_sha } }));
        return id;
      } catch (e) { get().flash(String(e).replace(/^fatal: /, "").slice(0, 160)); return ""; }
    },
    wtMerge: async (sid) => {
      const p = cur(); const s = p?.sessions.find((x) => x.id === sid); if (!p || !s?.wt) return;
      try {
        await api.wtMerge(p.root, s.wt.path, s.wt.branch, `Tern: ${s.title}`);
        patchSession(p.id, sid, (x) => ({ wt: x.wt && { ...x.wt, merged: true } }));
        get().flash(`Merged into ${s.wt.base}`); await get().reloadClean(p.id); await get().refreshGit(p.id);
      } catch (e) { get().flash(String(e).slice(0, 200)); }
    },
    wtDiscard: async (sid) => {
      const p = cur(); const s = p?.sessions.find((x) => x.id === sid); if (!p || !s?.wt) return;
      await api.wtRemove(p.root, s.wt.path, s.wt.branch).catch(() => {});
      get().closeSession(sid); get().flash("Worktree discarded");
    },
    // ---- Checkpoints: restore the files to how they were before a turn (and undo that restore).
    restoreCheckpoint: async (sid, idx) => {
      const p = cur(); const s = p?.sessions.find((x) => x.id === sid); const m = s?.msgs[idx]; if (!p || !s || m?.kind !== "checkpoint") return;
      try {
        const cwd = cwdOf(p, s);
        const safety = m.restored ? await api.checkpointRestore(cwd, m.safety!) : await api.checkpointRestore(cwd, m.before);
        patchSession(p.id, sid, (x) => ({ msgs: x.msgs.map((y, i) => (i === idx && y.kind === "checkpoint" ? { ...y, restored: !m.restored, safety: m.restored ? undefined : safety } : y)) }));
        await get().reloadClean(p.id); await get().refreshGit(p.id);
        get().flash(m.restored ? "Restore undone" : "Files restored to before this turn");
      } catch (e) { get().flash(String(e).slice(0, 160)); }
    },
    askFix: async (id) => {
      const r = get().runs[id]; if (!r) return;
      const log = termTail(id, 80);
      const sid = get().newSession(); if (!sid) return;
      await get().send(`The task \`${r.cmd}\` ("${r.title}") failed with exit code ${r.code ?? "?"}.\n\nLast output:\n\`\`\`\n${log || "(no output captured)"}\n\`\`\`\n\nFind the root cause in this project and fix it. Do not just re-run the task.`, sid);
    },
    resumeSession: (cliId, title, msgs, cwd) => {
      const p = cur(); if (!p) return;
      const open = p.sessions.find((x) => x.cliId === cliId);
      if (open) { get().setSession(open.id); return; }
      const s: Session = { ...blankConvo(), msgs, id: uid(), title: title.slice(0, 32), cliId, unread: false, mode: get().settings.claudeMode, engine: get().settings.claudeEngine === "stream" ? undefined : "cli", cwd: cwd && cleanPath(cwd) !== p.root ? cleanPath(cwd) : undefined };
      patch(p.id, (q) => ({ sessions: [...q.sessions, s] }));
      get().setSession(s.id); set({ showClaude: true });
    },
    setSessionMode: (mode, sid) => {
      const p = cur(); const id = sid ?? p?.activeSession; if (!p || !id) return;
      const cs = sessOf(id);
      if (cs?.engine === "cli" && live.has(id) && (cs.status === "working" || cs.status === "waiting")) {
        // during a turn the CLI keeps its mode until the turn ends (a restart would stop the work); the chip shows both
        patchSession(p.id, id, (x) => ({ pendingMode: mode === x.mode ? undefined : mode, restart: mode !== x.mode }));
        return;
      }
      patchSession(p.id, id, () => ({ mode, pendingMode: undefined }));
      if (cs?.engine === "cli") { // the CLI starts again in that mode (same conversation); a quick series of clicks restarts it once
        clearTimeout(modeTimers.get(id));
        modeTimers.set(id, setTimeout(() => { modeTimers.delete(id); const x = sessOf(id); if (!x || !live.has(id)) return;
          if (x.status === "working" || x.status === "waiting") patchSession(p.id, id, () => ({ restart: true })); else get().restartSession(id); }, 900));
        return;
      }
      if (live.has(id)) void writeLine(id, control({ subtype: "set_permission_mode", mode })).catch(() => {});
    },
    /** Switch a session between the CLI engine and the stream engine; the same conversation goes on (--resume). */
    setEngine: (sid, engine) => {
      const p = projOf(sid); const s = sessOf(sid); if (!p || !s) return;
      if (s.status === "working" || s.status === "waiting") { get().flash("Wait until Claude has finished, then switch"); return; }
      patchSession(p.id, sid, () => ({ engine: engine === "cli" ? "cli" : undefined, cliTerm: undefined }));
      if (live.has(sid)) { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); }
      get().flash(engine === "cli" ? "CLI engine: the real interactive claude runs behind this chat" : "Stream engine (claude -p)");
    },
    showCliTerm: (sid, on) => { const p = projOf(sid); if (p) patchSession(p.id, sid, () => ({ cliTerm: on ? "manual" : undefined })); },
    setModel: (sid, alias) => {
      const p = cur(); if (!p) return;
      patchSession(p.id, sid, () => ({ modelPref: alias || undefined }));
      if (sessOf(sid)?.engine === "cli") { if (live.has(sid)) get().restartSession(sid); return; }
      if (live.has(sid) && alias) void writeLine(sid, control({ subtype: "set_model", model: alias })).catch(() => {});
    },
    setEffort: (sid, effort) => {
      const p = cur(); const s = p?.sessions.find((x) => x.id === sid); if (!p || !s) return;
      patchSession(p.id, sid, () => ({ effort: effort || undefined, restart: live.has(sid) }));
      if (live.has(sid) && s.status !== "working" && s.status !== "waiting") { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); patchSession(p.id, sid, () => ({ restart: false })); }
      else if (live.has(sid)) get().flash("Effort applies from the next message");
    },
    send: async (text, sidArg, opts) => {
      const p = cur(); if (!p || (!text.trim() && !opts?.images?.length)) return;
      const sid = sidArg ?? p.activeSession ?? get().newSession();
      const s = get().projects.find((x) => x.id === p.id)!.sessions.find((x) => x.id === sid)!;
      if ((s.status === "working" || s.status === "waiting") && s.engine === "cli") { // the CLI queues it itself (and may take it into the turn that is running)
        patchSession(p.id, sid, (x) => ({ msgs: [...x.msgs, { kind: "user", text, images: opts?.images }] }));
        try { await writeLine(sid, { type: "user", message: { role: "user", content: toBlocks(text, opts?.images) } }); } catch (e) { get().flash(String(e).slice(0, 120)); }
        return;
      }
      if (s.status === "working" || s.status === "waiting") { patchSession(p.id, sid, (x) => ({ queue: [...(x.queue ?? []), text] })); return; } // typed ahead: goes out when Claude is done
      turnGen.set(sid, (turnGen.get(sid) ?? 0) + 1); // a newer turn invalidates any pending interrupt fallback
      if (get().settings.autoSave) await get().flushSaves(); // Claude must see what is on screen
      const cwd = cwdOf(p, s);
      patchSession(p.id, sid, (x) => ({ status: "working", suggestion: undefined, msgs: [...x.msgs, { kind: "user", text, images: opts?.images }], title: x.msgs.length === 0 && !x.wt ? text.slice(0, 32) : x.title }));
      const before = await api.checkpointCreate(cwd, "before: " + text.slice(0, 50)).catch(() => null); // so this turn can be diffed and rolled back
      if (before) pendingBefore.set(sid, before);
      try { await writeLine(sid, { type: "user", message: { role: "user", content: toBlocks(text, opts?.images) } }); }
      catch (e) { patchSession(p.id, sid, (x) => ({ status: "error", msgs: [...x.msgs, { kind: "error", text: String(e) }] })); }
    },
    /** Interrupt like Esc in the CLI: Claude stops, the session stays warm. If it does not answer, the process is ended. */
    stop: (sid) => {
      const p = cur(); const id = sid ?? p?.activeSession; if (!p || !id) return;
      if (!live.has(id)) { patchSession(p.id, id, () => ({ status: "idle" })); return; }
      void api.claudeWrite(id, JSON.stringify(control({ subtype: "interrupt" }))).catch(() => {});
      // Ctrl+C ends everything: the main turn, every running sub-agent and every background command
      const walk = (l: Msg[], out: string[]) => { for (const m of l) if (m.kind === "tool") { if (m.agent?.status === "running" && m.agent.taskId) out.push(m.agent.taskId); if (m.kids) walk(m.kids, out); } return out; };
      const cur0 = sessOf(id); const ids = [...walk(cur0?.msgs ?? [], []), ...(cur0?.tasks ?? []).map((t) => t.id)];
      if (cur0?.engine !== "cli") for (const tid of new Set(ids)) void api.claudeWrite(id, JSON.stringify(control({ subtype: "stop_task", task_id: tid }))).catch(() => {});
      const gen = turnGen.get(id) ?? 0;
      setTimeout(() => {
        const s = sessOf(id);
        if (s && (turnGen.get(id) ?? 0) === gen && (s.status === "working" || s.status === "waiting")) { intentionalStop.add(id); api.claudeStop(id); live.delete(id); mapSession(id, (x) => ({ ...reduce(x, { t: "result", error: false, interrupted: true, text: "", cost: x.lastTotal ?? 0, ms: 0, turns: 0, usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, thinking: 0 }, windows: {}, denials: [] }), lastTotal: 0 })); }
      }, 3000);
    },
    /** Answer a permission request / question / plan that Claude is waiting on. */
    answerCard: async (sid, id, a) => {
      const s = sessOf(sid); const card = s?.msgs.find((m): m is Extract<Msg, { kind: "perm" | "ask" | "plan" }> => (m.kind === "perm" || m.kind === "ask" || m.kind === "plan") && m.id === id); if (!s || !card) return;
      let response: Record<string, unknown>; let apply: (m: Msg) => Msg;
      if (card.kind === "ask") {
        response = { behavior: "allow", updatedInput: { ...card.input, answers: a.answers ?? {} } };
        apply = (m) => (m.kind === "ask" ? { ...m, state: "answered", answers: a.answers ?? {} } : m);
      } else if (card.kind === "plan") {
        const ok = a.decision !== "deny";
        response = ok ? { behavior: "allow", updatedInput: { plan: card.plan }, ...(a.decision === "allowAlways" ? { updatedPermissions: [{ type: "setMode", mode: "acceptEdits", destination: "session" }] } : {}) } : { behavior: "deny", message: a.note || "Keep planning." };
        apply = (m) => (m.kind === "plan" ? { ...m, state: ok ? "approved" : "rejected", feedback: a.note } : m);
        if (ok) { const p = projOf(sid); if (p) patchSession(p.id, sid, () => ({ mode: a.decision === "allowAlways" ? "acceptEdits" : "manual" })); }
      } else {
        const ok = a.decision !== "deny";
        response = ok ? { behavior: "allow", updatedInput: card.input, ...(a.decision === "allowAlways" && card.suggestions?.length ? { updatedPermissions: card.suggestions } : {}) } : { behavior: "deny", message: a.note || "The user denied this action in Tern." };
        apply = (m) => (m.kind === "perm" ? { ...m, state: ok ? "allowed" : "denied", note: a.decision === "allowAlways" ? "always" : a.note } : m);
      }
      try { await writeLine(sid, { type: "control_response", response: { subtype: "success", request_id: id, response } }); } catch (e) { get().flash(String(e).slice(0, 120)); return; }
      mapSession(sid, (x) => { const msgs = resolveCard(x.msgs, id, apply); return { msgs, status: msgs.some((m) => (m.kind === "perm" || m.kind === "ask" || m.kind === "plan") && m.state === "pending") ? "waiting" : "working" }; });
    },
    /** Ctrl+B: move a running tool (a long Bash command) to the background so Claude can carry on. */
    backgroundTool: async (sid, toolUseId) => {
      if (sessOf(sid)?.engine === "cli") { void api.clieKeys(sid, "\x02"); get().flash("Sent Ctrl+B to the CLI (run in the background)"); return; }
      try { const r = await ctl(sid, "background_tasks", { tool_use_id: toolUseId }); get().flash(r.backgrounded ? "Running in the background" : "That command is not running any more"); }
      catch (e) { get().flash(String(e).slice(0, 100)); }
    },
    stopTask: async (sid, taskId) => { try { await ctl(sid, "stop_task", { task_id: taskId }); } catch (e) { get().flash(String(e).slice(0, 100)); } },
    /** Ctrl+X Ctrl+S: interrupt what Claude is doing and send this message right now instead of queueing it. */
    sendNow: async (sid, text) => {
      const s = sessOf(sid); if (!s) return;
      if (s.status === "working" || s.status === "waiting") {
        get().stop(sid);
        for (let i = 0; i < 50; i++) { await new Promise((r) => setTimeout(r, 100)); const x = sessOf(sid); if (x && x.status !== "working" && x.status !== "waiting") break; }
      }
      await get().send(text, sid);
    },
    /** Stop the process so the next message starts a fresh one that resumes the same conversation (reloads plugins, settings, directories). */
    restartSession: (sid) => { const p = projOf(sid); if (!p) return; if (live.has(sid)) { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); } patchSession(p.id, sid, () => ({ restart: false, status: "idle" }));
      // start it again right away with the same conversation (--resume), so tools, MCP servers, plugins and settings are fresh
      setTimeout(() => { ensureLive(sid).then(() => get().flash("Claude restarted — same conversation, tools and settings reloaded")).catch((e) => get().flash("Restart failed: " + String(e).slice(0, 80))); }, 400); },
    /** Open this same conversation in the interactive Claude Code CLI, in Tern's terminal panel (for what only the interactive CLI has, e.g. Artifacts). Tern's own process for it stops first so the two don't write to one session. */
    continueInTerminal: (sid) => {
      const p = projOf(sid); const s = sessOf(sid); if (!p || !s) return;
      if (!s.cliId) { get().flash("Send a message first — there is no conversation to continue yet"); return; }
      if (live.has(sid)) { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); }
      patchSession(p.id, sid, () => ({ status: "idle" }));
      const dir = cwdOf(p, s).replace(/'/g, "'\\''");
      get().runTask({ id: "claude-cli", group: "Scripts", title: "Claude CLI · " + (s.title || "session"), cmd: `cd '${dir}' && claude --resume ${s.cliId}`, heavy: false, needs: [] });
      get().flash("Opened in the terminal below. When you are done there, ↻ Restart here to load what happened.");
    },
    addDir: (sid, dir) => { const p = projOf(sid); if (!p) return; patchSession(p.id, sid, (x) => ({ addDirs: [...new Set([...(x.addDirs ?? []), dir])] })); get().restartSession(sid); },
    setColor: (sid, c) => { const p = projOf(sid); if (p) patchSession(p.id, sid, () => ({ color: c })); },
    /** Rewind the conversation to just before a message of yours (and optionally put the files back as they were then). */
    rewindSession: async (sid, msgIndex, files) => {
      const p = projOf(sid); const s = sessOf(sid); if (!p || !s) return;
      const target = s.msgs[msgIndex]; if (!target || target.kind !== "user") return;
      const keep = s.msgs.slice(0, msgIndex).filter((m) => m.kind === "user" && !m.text.startsWith("!")).length;
      if (files) { const cps = s.msgs.map((m, i) => [m, i] as const).filter(([m, i]) => i > msgIndex && m.kind === "checkpoint" && !m.restored).reverse(); for (const [, i] of cps) await get().restoreCheckpoint(sid, i); }
      let cli = s.cliId;
      if (s.cliId) { try { cli = await api.claudeRewind(cwdOf(p, s), s.cliId, keep); } catch (e) { get().flash("Could not rewind: " + String(e).slice(0, 80)); return; } }
      if (live.has(sid)) { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); }
      patchSession(p.id, sid, (x) => ({ cliId: cli, msgs: x.msgs.slice(0, msgIndex), status: "idle", queue: [], todos: undefined, lastTotal: 0, fork: false }));
      get().setDraft(sid + "@" + p.id, target.text); get().flash(files ? "Rewound conversation and files" : "Rewound conversation");
    },
    /** `!command` in the chat box: run it in the session's folder and show the output as a tool card (Claude is not involved). */
    runShellInChat: async (sid, cmd) => {
      const p = cur(); const s = p?.sessions.find((x) => x.id === sid); if (!p || !s) return;
      const id = "sh-" + uid(); const card = (st: "run" | "done" | "err", result?: string): Msg => ({ kind: "tool", id, name: "Bash", summary: "!" + cmd, input: { command: cmd }, state: st, result });
      patchSession(p.id, sid, (x) => ({ msgs: [...x.msgs, { kind: "user", text: "!" + cmd }, card("run")] }));
      const out = await api.shellExec(cwdOf(p, s), cmd).catch((e) => "Error: " + e);
      patchSession(p.id, sid, (x) => ({ msgs: x.msgs.map((m) => (m.kind === "tool" && m.id === id ? card("done", out.trim() || "(no output)") : m)) }));
    },
    unqueue: (sid, i) => { const p = cur(); if (p) patchSession(p.id, sid, (x) => ({ queue: (x.queue ?? []).filter((_, j) => j !== i) })); },
    renameSession: (sid, title) => { const p = cur(); if (p && title.trim()) patchSession(p.id, sid, () => ({ title: title.trim().slice(0, 40) })); },
    setSuggestion: (sid, text) => { const p = projOf(sid); if (p) patchSession(p.id, sid, () => ({ suggestion: text })); },
    dismissSuggestion: (sid) => { const p = cur(); if (p) patchSession(p.id, sid, () => ({ suggestion: undefined })); },
    /** Branch the conversation: a new session that continues from this one's history without changing it (claude --fork-session). */
    forkSession: (sid) => {
      const p = cur(); const s = p?.sessions.find((x) => x.id === sid); if (!p || !s?.cliId) { get().flash("Nothing to fork yet"); return; }
      const f: Session = { ...blankConvo(), msgs: s.msgs.filter((m) => m.kind !== "checkpoint").slice(-200), id: uid(), title: ("↳ " + s.title).slice(0, 32), cliId: s.cliId, fork: true, unread: false, mode: s.mode, modelPref: s.modelPref, effort: s.effort, cwd: s.cwd, wt: s.wt, usage: { ...s.usage }, ctx: s.ctx, window: s.window, info: s.info };
      patch(p.id, (q) => ({ sessions: [...q.sessions, f] })); get().setSession(f.id); set({ showClaude: true });
    },

    // ---- Run panel: scripts, Capacitor, Gradle / Xcode builds. Heavy builds queue (one at a time) unless parallel builds are allowed.
    runTask: (t, opts) => {
      const p = cur(); if (!p) return "";
      if (t.steps?.length) { const [prep, ...rest] = t.steps; const pid = get().runTask(prep, opts); rest.forEach((x) => get().runTask(x, { after: pid })); return pid; }
      const id = uid(); makeTerm(id);
      patch(p.id, (q) => ({ terms: [...q.terms, { id, title: t.title, run: true }], activeTerm: id }));
      set((st) => ({ showTerm: true, runs: { ...st.runs, [id]: { id, projectId: p.id, title: t.title, cmd: t.cmd, heavy: t.heavy, status: "queued", after: opts?.after } } }));
      schedule();
      return id;
    },
    stopRun: (id) => {
      const r = get().runs[id]; if (!r) return;
      if (r.status === "queued") { setRun(id, { status: "stopped", stopping: true }); termNote(id, "Cancelled before it started"); schedule(); return; }
      if (r.status !== "running") return;
      setRun(id, { stopping: true });
      api.termWrite(id, "\x03");                                             // Ctrl-C first, like a person would
      setTimeout(() => { if (get().runs[id]?.status === "running") api.termClose(id); }, 2500); // then make sure
    },
    rerunRun: (id) => { const r = get().runs[id]; if (r) get().runTask({ id: "rerun", group: "Scripts", title: r.title, cmd: r.cmd, heavy: r.heavy, needs: [] }); },
    refreshRun: async () => {
      const p = cur(); if (!p) return; const s = get().settings;
      const [info, tc] = await Promise.all([api.projectInfo(p.root), api.toolchain(p.root, p.javaHome || s.javaHome, p.androidHome || s.androidHome)]);
      set((st) => ({ runInfo: { ...st.runInfo, [p.root]: { info, tc } } }));
    },
    setWebBuild: (script) => { const p = cur(); if (p) patch(p.id, () => ({ webBuild: script })); },
    runExit: (id, code) => {
      const r = get().runs[id]; if (!r || r.status === "ok" || r.status === "fail") return;
      const status: RunStatus = r.stopping ? "stopped" : code === 0 ? "ok" : "fail";
      setRun(id, { status, code });
      const msg = status === "ok" ? `✓ ${r.title}` : status === "fail" ? `✗ ${r.title} failed (exit ${code ?? "?"})` : `■ ${r.title} stopped`;
      get().flash(msg);
      if (status !== "stopped" && typeof document !== "undefined" && !document.hasFocus()) void api.notify("Tern", msg);
      schedule();
    },
    openTerm: () => {
      const p = cur(); if (!p) return;
      const t: TermTab = { id: uid(), title: `Terminal ${p.terms.length + 1}` };
      patch(p.id, (q) => ({ terms: [...q.terms, t], activeTerm: t.id }));
      set({ showTerm: true });
    },
    closeTerm: (id) => {
      const p = cur(); if (!p) return;
      api.termClose(id);
      const r = get().runs[id];
      if (r && (r.status === "running" || r.status === "queued")) { set((x) => ({ runs: { ...x.runs, [id]: { ...r, status: "stopped", stopping: true } } })); setTimeout(schedule, 0); }
      const terms = p.terms.filter((t) => t.id !== id);
      patch(p.id, () => ({ terms, activeTerm: p.activeTerm === id ? terms[terms.length - 1]?.id : p.activeTerm }));
      if (!terms.length) set({ showTerm: false });
    },
    setTerm: (id) => { const p = cur(); if (p) patch(p.id, () => ({ activeTerm: id })); },
  };
});

setDisplayHook(async (path) => {
  await useStore.getState().openFile(path);
  await new Promise((r) => setTimeout(r, 60));
  return viewRef.view;
});

// Route Claude process events (any project, even sleeping ones) into session state.
const turnGen = new Map<string, number>();
const ctlWait = new Map<string, { ok: (r: any) => void; no: (e: Error) => void }>();
/** Ask the running Claude process something over its control channel (models, context, usage, hooks, MCP, background tasks …). Starts it if needed. */
/** Control requests a CLI-engine session answers through a small hidden Stream helper (`claude -p`, no conversation):
 *  account usage and the model list (no model call), and ✨ Improve (a short rewrite that needs no conversation). */
const HELPER_CTL = new Set(["get_usage", "list_models", "side_question"]);
const helperOf = (sid: string) => sid + "~helper";
const helpers = new Map<string, Promise<void>>();
const modeTimers = new Map<string, ReturnType<typeof setTimeout>>();
function ensureHelper(sid: string): Promise<void> {
  const hid = helperOf(sid); const had = helpers.get(hid); if (had) return had;
  const p = projOf(sid); const s = sessOf(sid); if (!p || !s) return Promise.reject(new Error("session not found"));
  const run = api.claudeStart({ id: hid, cwd: cwdOf(p, s), mode: "default", model: s.modelPref, suggest: false }).catch((e) => { helpers.delete(hid); throw e; });
  helpers.set(hid, run); touchedAt.set(hid, Date.now()); return run;
}
export async function ctl(sid: string, subtype: string, extra: Record<string, unknown> = {}, timeoutMs = 15000): Promise<any> {
  const viaHelper = sessOf(sid)?.engine === "cli" && HELPER_CTL.has(subtype);
  if (viaHelper) { await ensureHelper(sid); touchedAt.set(helperOf(sid), Date.now()); sid = helperOf(sid); } else await ensureLive(sid);
  const id = rid();
  return new Promise((ok, no) => {
    const t = setTimeout(() => { ctlWait.delete(id); no(new Error(subtype + " timed out")); }, timeoutMs);
    ctlWait.set(id, { ok: (r) => { clearTimeout(t); ok(r); }, no: (e) => { clearTimeout(t); no(e); } });
    api.claudeWrite(sid, JSON.stringify({ type: "control_request", request_id: id, request: { subtype, ...extra } })).catch((e) => { clearTimeout(t); ctlWait.delete(id); no(new Error(String(e))); });
  });
}
let wired = false;
export async function wireClaude() {
  if (wired) return; wired = true;
  await api.onClaude((e) => {
    if (e.line?.includes('"control_response"')) { try { const j = JSON.parse(e.line); const w = ctlWait.get(j.response?.request_id); if (w) { ctlWait.delete(j.response.request_id); if (j.response.subtype === "success") w.ok(j.response.response ?? {}); else w.no(new Error(String(j.response.error ?? "failed"))); return; } } catch { /* not ours */ } }
    if (e.id.endsWith("~helper")) { if (e.exited) helpers.delete(e.id); return; } // the hidden helper: only its answers matter
    const proj = projOf(e.id); if (!proj) return;
    touchedAt.set(e.id, Date.now());
    if (e.exited) {
      flushDeltas(e.id); live.delete(e.id);
      const planned = intentionalStop.delete(e.id);
      mapSession(e.id, (x) => ({ lastTotal: 0, ...(x.status === "working" || x.status === "waiting") && !planned ? { status: "error" as const, msgs: [...x.msgs, { kind: "error" as const, text: "Claude stopped unexpectedly. Send another message to resume the conversation." }] } : {} }));
      return;
    }
    if (e.stderr) { const t = e.stderr.trim(); if (t) mapSession(e.id, (x) => ({ msgs: [...x.msgs, { kind: "error", text: t.slice(0, 400) }] })); return; }
    if (!e.line) return;
    if (e.line.includes('"control_response"')) { try { const j = JSON.parse(e.line); const w = ctlWait.get(j.response?.request_id); if (w) { ctlWait.delete(j.response.request_id); if (j.response.subtype === "success") w.ok(j.response.response ?? {}); else w.no(new Error(String(j.response.error ?? "failed"))); return; } } catch { /* fall through */ } }
    const sess = proj.sessions.find((x) => x.id === e.id);
    for (const ev of parse(e.line, cwdOf(proj, sess))) {
      if (sess?.engine === "cli") cliQueue(e.id, ev); else applyEv(e.id, ev);
    }
  });
}

/** One event from Claude into the session (and what follows from it: files touched, notifications, end of turn). */
function applyEv(id: string, ev: Ev) {
  const proj = projOf(id); if (!proj) return; const sess = sessOf(id); const e = { id };
  if (sess?.engine === "cli" && isDupText(id, ev)) return;
    if (ev.t === "delta") { queueDelta(e.id, ev.block, ev.text); return; }
    flushDeltas(e.id);
    if (ev.t === "rate") { useStore.setState((s) => ({ rate: { five: ev.five ?? s.rate?.five, week: ev.week ?? s.rate?.week } })); return; }
    mapSession(e.id, (x) => reduce(x, ev));
    if (ev.t === "blocks" && ev.touched.length && !sess?.wt) { // a worktree session edits its own copy; the main checkout is untouched until you merge
      useStore.setState((s) => ({ projects: s.projects.map((p) => (p.id === proj.id ? { ...p, touched: [...new Set([...p.touched, ...ev.touched])] } : p)) }));
      useStore.getState().reloadClean(proj.id); useStore.getState().refreshGit(proj.id);
    }
    if (ev.t === "tern" && ev.what === "mode" && ev.mode) mapSession(e.id, () => ({ mode: ev.mode! }));
    if (ev.t === "tern" && ev.what === "terminal_done") mapSession(e.id, (x) => ({ cliWait: undefined, ...(x.cliTerm === "auto" ? { cliTerm: undefined } : {}) }));
    if (ev.t === "tern" && ev.what === "cli_waiting") { mapSession(e.id, () => ({ cliWait: ev.text || "It is asking something only the CLI can take" })); if (typeof document !== "undefined" && !document.hasFocus()) void api.notify("Claude is waiting in the CLI", `${proj.name}: ${ev.text ?? "an answer"}`); }
    if (ev.t === "tern" && ev.what === "terminal") { mapSession(e.id, (x) => ({ cliTerm: x.cliTerm ?? "auto", cliWhy: ev.text })); if (typeof document !== "undefined" && !document.hasFocus()) void api.notify("Claude needs you in the CLI", `${proj.name}: ${ev.text ?? "a dialog is open"}`); }
    if (ev.t === "perm" && typeof document !== "undefined" && !document.hasFocus()) void api.notify("Claude needs your answer", `${proj.name}: ${ev.tool === "AskUserQuestion" ? "a question" : ev.tool === "ExitPlanMode" ? "a plan to approve" : "permission for " + ev.tool}`);
    if (ev.t === "result") onTurnEnd(e.id, ev.error);
}

/** CLI engine: the CLI logs a paragraph once it is complete. Show it the way the Stream engine does (written out, quickly),
 *  and keep every later event in order behind it. */
/** CLI engine safety net: a paragraph already shown in this turn (and no open block it would complete) is not added twice. */
function isDupText(id: string, ev: Ev): boolean {
  const sess = sessOf(id); if (!sess || ev.t !== "blocks" || ev.parent || ev.blocks.length !== 1 || ev.blocks[0].kind !== "text") return false;
  const txt = (ev.blocks[0] as { text: string }).text.trim(); const lastUser = sess.msgs.map((m) => m.kind).lastIndexOf("user");
  if (sess.msgs.some((m) => m.kind === "text" && m.open)) return false;
  return sess.msgs.slice(lastUser + 1).some((m) => m.kind === "text" && m.text.trim() === txt);
}
const cliQ = new Map<string, Ev[]>(); const cliBusy = new Set<string>();
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
function cliQueue(id: string, ev: Ev) {
  const q = cliQ.get(id) ?? []; q.push(ev); cliQ.set(id, q);
  if (cliBusy.has(id)) return; cliBusy.add(id);
  void (async () => {
    try {
      for (let next = q.shift(); next; next = q.shift()) {
        if (isDupText(id, next)) continue; // already shown
        const text = next.t === "blocks" && !next.parent && !next.streamed && next.blocks.length === 1 && next.blocks[0].kind === "text" ? next.blocks[0].text : ""; // streamed live already: nothing to write out
        if (text) {
          mapSession(id, (x) => reduce(x, { t: "start", block: "text" }));
          const total = Math.max(120, Math.min(900, text.length * 3)), steps = Math.max(1, Math.round(total / 16)), size = Math.ceil(text.length / steps);
          for (let i = 0; i < text.length; i += size) { mapSession(id, (x) => reduce(x, { t: "delta", block: "text", text: text.slice(i, i + size) })); await sleep(16); }
          mapSession(id, (x) => reduce(x, { t: "stop" }));
        }
        applyEv(id, next);
      }
    } finally { cliBusy.delete(id); if ((cliQ.get(id) ?? []).length) cliQueue(id, cliQ.get(id)!.shift()!); }
  })();
}

/** A turn finished: checkpoint, unread dot, refresh files, notify, and send the next queued message. */
function onTurnEnd(sid: string, failed: boolean) {
  const proj = projOf(sid); const sess = sessOf(sid); if (!proj || !sess) return;
  const st = useStore.getState();
  mapSession(sid, () => ({ unread: st.activeId !== proj.id || proj.activeSession !== sid }));
  const before = pendingBefore.get(sid); pendingBefore.delete(sid);
  if (before) void (async () => {
    const cwd = cwdOf(proj, sess);
    const after = await api.checkpointCreate(cwd, "after").catch(() => null); if (!after) return;
    const files = await api.checkpointFiles(cwd, before, after).catch(() => []);
    if (files.length) mapSession(sid, (x) => ({ msgs: [...x.msgs, { kind: "checkpoint", before, after, files }] }));
  })();
  if (!sess.wt) { st.reloadClean(proj.id); st.refreshGit(proj.id); }
  if (typeof document !== "undefined" && !document.hasFocus()) void api.notify(failed ? "Claude hit an error" : "Claude finished", proj.name);
  if (sess.restart) { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); mapSession(sid, (x) => ({ restart: false, ...(x.pendingMode ? { mode: x.pendingMode, pendingMode: undefined } : {}) })); }
  const next = sess.queue?.[0];
  if (next !== undefined) { mapSession(sid, (x) => ({ queue: (x.queue ?? []).slice(1) })); setTimeout(() => void useStore.getState().send(next, sid), 50); }
}

// Idle Claude processes are ended after a few minutes (each is a Node process); the conversation is resumed on the next message.
setInterval(() => {
  const s = useStore.getState(); const warm = Math.max(1, s.settings.keepWarmMin) * 60_000;
  for (const hid of [...helpers.keys()]) if (Date.now() - (touchedAt.get(hid) ?? 0) > warm) { helpers.delete(hid); api.claudeStop(hid); }
  for (const sid of [...live]) {
    const x = sessOf(sid); if (!x || x.status === "working" || x.status === "waiting") continue;
    if (Date.now() - (touchedAt.get(sid) ?? 0) > warm) { intentionalStop.add(sid); api.claudeStop(sid); live.delete(sid); }
  }
}, 30_000);

// Projects nobody touched for a while give back their language servers (editor states and Claude sessions stay).
setInterval(() => {
  const s = useStore.getState();
  for (const p of s.projects) {
    if (p.id === s.activeId || p.asleep || !hasServers(p.root) || Date.now() - p.lastActive < SLEEP_MS) continue;
    stopServers(p.root);
    useStore.setState((x) => ({ projects: x.projects.map((q) => (q.id === p.id ? { ...q, asleep: true } : q)) }));
  }
}, 60_000);

useStore.subscribe((s) => {
  const slim = s.projects.map((p) => ({
    id: p.id, name: p.name, root: p.root, color: p.color, activeSession: p.activeSession, split: p.split, panes: p.panes, javaHome: p.javaHome, androidHome: p.androidHome,
    restoreTabs: p.restore ?? { tabs: p.tabs.map((t) => t.path), active: p.active, expanded: Object.keys(p.expanded).filter((k) => p.expanded[k] && k !== p.root) },
    sessions: p.sessions.map((x) => ({ ...x, queue: undefined, restart: undefined, suggestion: undefined, thinkingTokens: undefined, compacting: undefined, msgs: slimMsgs(x.msgs.slice(-200)) })),
  }));
  try { localStorage.setItem(KEY, JSON.stringify({ projects: slim, activeId: s.activeId })); } catch { /* quota */ }
});

// Remember whether the Claude panel was open.
useStore.subscribe((st, prev) => { if (st.showClaude !== prev.showClaude && st.layout.claudeOpen !== st.showClaude) st.setLayout({ claudeOpen: st.showClaude }); });

if (typeof window !== "undefined") window.addEventListener("blur", () => { const st = useStore.getState(); if (st.settings.autoSave) void st.flushSaves(); });

// The file tree is for people; remember when it was hidden so an agent-first layout survives restarts.
useStore.subscribe((s, prev) => { if (s.showTree !== prev.showTree) { try { localStorage.setItem(LKEY, JSON.stringify({ ...readJSON<Partial<Layout>>(LKEY, {}), treeOpen: s.showTree })); } catch { /* ignore */ } } });
