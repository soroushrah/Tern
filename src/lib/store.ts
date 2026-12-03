import { create } from "zustand";
import { EditorState, Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { api, Entry, ProjectInfo, Toolchain, Mem } from "./api";
import { baseExtensions, kindOf, languageFor } from "./editor";
import { buildKeymap, parseJetBrainsKeymap, resolveChain, USER_KEYMAP_XML, Action } from "./keymap";
import { Msg, parseLine } from "./claude";
import { RunTask, parallelFor } from "./tasks";
import { make as makeTerm, note as termNote, hooks as termHooks, tail as termTail } from "./terms";
import { lspExtensionFor, setDisplayHook, stopServers, hasServers } from "./lsp";

export interface Tab { path: string; dirty: boolean }
export type Status = "idle" | "working" | "done" | "error";
export interface Session { id: string; title: string; cliId?: string; status: Status; msgs: Msg[]; unread: boolean; mode: string; cost?: number; lastMs?: number; wt?: Worktree; cwd?: string }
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
  selDir?: string; webBuild?: string; sessions: Session[]; activeSession?: string; terms: TermTab[]; activeTerm?: string;
  restore?: Restore; asleep?: boolean; lastActive: number; split: Split; panes: string[];
}
export type Overlay = null | "search" | "switcher" | "commit" | "settings" | "run";
export type Center = "editor" | "review";
export interface Settings { theme: "dark" | "light"; fontSize: number; formatOnSave: boolean; claudeMode: string; copyOnSelect: boolean; autoSave: boolean; buildMode: "auto" | "low" | "fast"; parallelBuilds: "auto" | "on" | "off"; javaHome: string; androidHome: string }
export interface Layout { tree: number; claude: number; term: number; claudeDock: "side" | "bottom"; claudeH: number; claudeOpen: boolean; claudeMax: boolean }

interface S {
  projects: Project[]; activeId?: string; overlay: Overlay; searchTab: string; searchQ: string; searchScope: string; center: Center;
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
  newSession: () => string; setSession: (id: string) => void; send: (text: string, sid?: string) => Promise<void>; stop: (sid?: string) => void;
  setSessionCwd: (sid: string, cwd?: string) => void; setSplit: (s: Split) => void; swapPanes: (i: number, j: number) => void; showInPane: (index: number, sid: string) => void;
  newWorktreeSession: (name?: string) => Promise<string>; wtMerge: (sid: string) => Promise<void>; wtDiscard: (sid: string) => Promise<void>;
  restoreCheckpoint: (sid: string, idx: number) => Promise<void>; askFix: (runId: string) => Promise<void>;
  setSessionMode: (mode: string, sid?: string) => void; closeSession: (id: string) => void; resumeSession: (cliId: string, title: string, msgs: Msg[], cwd?: string) => void;
  openTerm: () => void; closeTerm: (id: string) => void; setTerm: (id: string) => void;
  setOverlay: (o: Overlay, tab?: string, q?: string, scope?: string) => void; selectDir: (path?: string) => void; setCenter: (c: Center) => void; flash: (t: string) => void;
  setSettings: (s: Partial<Settings>) => void; setLayout: (l: Partial<Layout>) => void; loadKeymap: () => Promise<void>;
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
const settings0: Settings = { theme: "dark", fontSize: 13, formatOnSave: false, claudeMode: "acceptEdits", copyOnSelect: true, autoSave: true, buildMode: "auto", parallelBuilds: "auto", javaHome: "", androidHome: "", ...readJSON<Partial<Settings>>(SKEY, {}) };
const layout0: Layout = { tree: 264, claude: 392, term: 240, claudeDock: "side", claudeH: 300, claudeOpen: false, claudeMax: false, ...readJSON<Partial<Layout>>(LKEY, {}) };
export function applyTheme(s: Settings) {
  document.documentElement.dataset.theme = s.theme;
  document.documentElement.style.setProperty("--code-size", s.fontSize + "px");
}
applyTheme(settings0);

const pendingBefore = new Map<string, string>();
// ---- streaming: text deltas are coalesced (~every 40 ms) so a fast stream does not re-render the whole app per token
const deltas = new Map<string, string>(); let deltaTimer: ReturnType<typeof setTimeout> | undefined;
function mapSession(sid: string, f: (x: Session) => Partial<Session>) {
  useStore.setState((s) => ({ projects: s.projects.map((p) => (p.sessions.some((x) => x.id === sid) ? { ...p, sessions: p.sessions.map((x) => (x.id === sid ? { ...x, ...f(x) } : x)) } : p)) }));
}
function appendText(msgs: Msg[], text: string): Msg[] {
  const last = msgs[msgs.length - 1];
  if (last?.kind === "text" && last.streaming) return [...msgs.slice(0, -1), { ...last, text: last.text + text }];
  return [...msgs, { kind: "text", text, streaming: true }];
}
function flushDeltas(sid?: string) {
  for (const [id, t] of [...deltas]) { if (sid && id !== sid) continue; deltas.delete(id); mapSession(id, (x) => ({ msgs: appendText(x.msgs, t) })); }
}
function queueDelta(sid: string, t: string) { deltas.set(sid, (deltas.get(sid) ?? "") + t); if (!deltaTimer) deltaTimer = setTimeout(() => { deltaTimer = undefined; flushDeltas(); }, 40); }
/** The complete assistant message replaces the streamed text it was built from (no duplicate bubble). */
function mergeFinal(msgs: Msg[], add: Msg[]): Msg[] {
  const out = [...msgs];
  for (const m of add) {
    if (m.kind === "text") { const i = out.findIndex((x) => x.kind === "text" && x.streaming); if (i >= 0) { out[i] = { kind: "text", text: m.text }; continue; } }
    out.push(m);
  }
  return out;
}
const settled = (msgs: Msg[]): Msg[] => msgs.filter((m) => !(m.kind === "text" && m.streaming && !m.text)).map((m) => (m.kind === "text" && m.streaming ? { kind: "text", text: m.text } : m));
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
    const env = await api.taskEnvironment(proj.root, st.settings.javaHome, st.settings.androidHome);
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
    showTree: true, showClaude: layout0.claudeOpen, showTerm: false, keymap: buildKeymap(userOverrides), keymapSource: "built-in defaults",
    cursor: { line: 1, col: 1 }, settings: settings0, layout: layout0, nav: { stack: [], idx: -1 },

    flash: (t) => { set({ toast: t }); setTimeout(() => get().toast === t && set({ toast: undefined }), 2400); },
    setOverlay: (overlay, tab = "all", q = "", scope = "") => set({ overlay, searchTab: tab, searchQ: q, searchScope: scope }),
    selectDir: (path) => { const p = cur(); if (p) patch(p.id, () => ({ selDir: path })); },
    setCenter: (center) => set({ center }),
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
      const s: Session = { id: uid(), title: `Session ${p.sessions.length + 1}`, status: "idle", msgs: [], unread: false, mode: get().settings.claudeMode };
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
      while (ids.length < n) { const x: Session = { id: uid(), title: `Session ${p.sessions.length + made.length + 1}`, status: "idle", msgs: [], unread: false, mode: get().settings.claudeMode }; made.push(x); ids.push(x.id); }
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
      if (p.sessions.find((x) => x.id === sid)?.status === "working") api.claudeStop(sid);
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
      const s: Session = { id: uid(), title: title.slice(0, 32), cliId, status: "idle", msgs, unread: false, mode: get().settings.claudeMode, cwd: cwd && cleanPath(cwd) !== p.root ? cleanPath(cwd) : undefined };
      patch(p.id, (q) => ({ sessions: [...q.sessions, s] }));
      get().setSession(s.id); set({ showClaude: true });
    },
    setSessionMode: (mode, sid) => { const p = cur(); const id = sid ?? p?.activeSession; if (p && id) patchSession(p.id, id, () => ({ mode })); },
    send: async (text, sidArg) => {
      const p = cur(); if (!p || !text.trim()) return;
      if (get().settings.autoSave) await get().flushSaves(); // Claude must see what is on screen
      const sid = sidArg ?? p.activeSession ?? get().newSession();
      const s = get().projects.find((x) => x.id === p.id)!.sessions.find((x) => x.id === sid)!;
      if (s.status === "working") return;
      const cwd = cwdOf(p, s);
      patchSession(p.id, sid, (x) => ({ status: "working", msgs: [...x.msgs, { kind: "user", text }], title: x.msgs.length === 0 && !x.wt ? text.slice(0, 32) : x.title }));
      const before = await api.checkpointCreate(cwd, "before: " + text.slice(0, 50)).catch(() => null); // so this turn can be diffed and rolled back
      if (before) pendingBefore.set(sid, before);
      try { await api.claudeSend({ id: sid, cwd, prompt: text, resume: s.cliId, mode: s.mode }); }
      catch (e) { patchSession(p.id, sid, (x) => ({ status: "error", msgs: [...x.msgs, { kind: "error", text: String(e) }] })); }
    },
    stop: (sid) => { const p = cur(); const id = sid ?? p?.activeSession; if (p && id) { api.claudeStop(id); patchSession(p.id, id, () => ({ status: "idle" })); } },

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
      const [info, tc] = await Promise.all([api.projectInfo(p.root), api.toolchain(p.root, s.javaHome, s.androidHome)]);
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
let wired = false;
export async function wireClaude() {
  if (wired) return; wired = true;
  await api.onClaude((e) => {
    const st = useStore.getState();
    const proj = st.projects.find((p) => p.sessions.some((s) => s.id === e.id));
    if (!proj) return;
    const upd = (f: (x: Session) => Partial<Session>) =>
      useStore.setState((s) => ({ projects: s.projects.map((p) => (p.id !== proj.id ? p : { ...p, sessions: p.sessions.map((x) => (x.id === e.id ? { ...x, ...f(x) } : x)) })) }));
    if (e.line && e.line.includes('"stream_event"')) { // partial output: show it as it arrives
      const pr = parseLine(e.line, proj.root).partial;
      if (pr?.start) { flushDeltas(e.id); mapSession(e.id, (x) => ({ msgs: x.msgs[x.msgs.length - 1]?.kind === "text" && (x.msgs[x.msgs.length - 1] as { streaming?: boolean }).streaming ? x.msgs : [...x.msgs, { kind: "text", text: "", streaming: true }] })); }
      else if (pr?.text) queueDelta(e.id, pr.text);
      return;
    }
    flushDeltas(e.id);
    if (e.stderr) upd((x) => ({ msgs: [...x.msgs, { kind: "error", text: e.stderr!.trim().slice(0, 400) }], status: "error" }));
    if (e.line) {
      const sess = proj.sessions.find((x) => x.id === e.id); const wt = !!sess?.wt;
      const r = parseLine(e.line, cwdOf(proj, sess));
      upd((x) => {
        const msgs = x.msgs.map((m) => (m.kind === "tool" && r.toolDone.some((d) => d.id === m.id) ? { ...m, state: (r.toolDone.find((d) => d.id === m.id)!.err ? "err" : "done") as "err" | "done" } : m));
        return { cliId: r.cliId ?? x.cliId, msgs: r.finished ? settled(mergeFinal(msgs, r.msgs)) : mergeFinal(msgs, r.msgs), ...(r.usage ? { cost: (x.cost ?? 0) + r.usage.cost, lastMs: r.usage.ms } : {}), status: r.finished ? (r.finished.error ? "error" : "done") : x.status };
      });
      if (r.touched.length && !wt) { // a worktree session edits its own copy; the main checkout is untouched until you merge
        useStore.setState((s) => ({ projects: s.projects.map((p) => (p.id === proj.id ? { ...p, touched: [...new Set([...p.touched, ...r.touched])] } : p)) }));
        useStore.getState().reloadClean(proj.id);
        useStore.getState().refreshGit(proj.id);
      }
    }
    if (e.done) {
      upd((x) => ({ msgs: settled(x.msgs), status: x.status === "working" ? "done" : x.status, unread: useStore.getState().activeId !== proj.id || proj.activeSession !== e.id }));
      const sess = proj.sessions.find((x) => x.id === e.id);
      const before = pendingBefore.get(e.id); pendingBefore.delete(e.id);
      if (before) void (async () => {
        const cwd = cwdOf(proj, sess);
        const after = await api.checkpointCreate(cwd, "after").catch(() => null); if (!after) return;
        const files = await api.checkpointFiles(cwd, before, after).catch(() => []);
        if (files.length) upd((x) => ({ msgs: [...x.msgs, { kind: "checkpoint", before, after, files }] }));
      })();
      if (!sess?.wt) { useStore.getState().reloadClean(proj.id); useStore.getState().refreshGit(proj.id); }
      if (!document.hasFocus()) void api.notify("Claude finished", proj.name);
    }
  });
}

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
    id: p.id, name: p.name, root: p.root, color: p.color, activeSession: p.activeSession, split: p.split, panes: p.panes,
    restoreTabs: p.restore ?? { tabs: p.tabs.map((t) => t.path), active: p.active, expanded: Object.keys(p.expanded).filter((k) => p.expanded[k] && k !== p.root) },
    sessions: p.sessions.map((x) => ({ ...x, msgs: x.msgs.slice(-200) })),
  }));
  try { localStorage.setItem(KEY, JSON.stringify({ projects: slim, activeId: s.activeId })); } catch { /* quota */ }
});

// Remember whether the Claude panel was open.
useStore.subscribe((st, prev) => { if (st.showClaude !== prev.showClaude && st.layout.claudeOpen !== st.showClaude) st.setLayout({ claudeOpen: st.showClaude }); });

if (typeof window !== "undefined") window.addEventListener("blur", () => { const st = useStore.getState(); if (st.settings.autoSave) void st.flushSaves(); });
