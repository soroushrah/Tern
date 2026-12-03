import { Extension, TransactionSpec } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { Text, ChangeSet } from "@codemirror/state";
import { LSPClient, LSPPlugin, Workspace, WorkspaceFile, languageServerExtensions } from "@codemirror/lsp-client";
import { create } from "zustand";
import { api } from "./api";
import { kindOf, Kind } from "./editor";

interface Lang { lang: string; langId: string; group: string; label: string }
const LANGS: Partial<Record<Kind, Lang>> = {
  php: { lang: "php", langId: "php", group: "php", label: "Intelephense" },
  ts: { lang: "ts", langId: "typescript", group: "ts", label: "TypeScript" },
  tsx: { lang: "tsx", langId: "typescriptreact", group: "ts", label: "TypeScript" },
  js: { lang: "js", langId: "javascript", group: "ts", label: "TypeScript" },
  py: { lang: "py", langId: "python", group: "py", label: "Pyright" },
  rs: { lang: "rs", langId: "rust", group: "rs", label: "rust-analyzer" },
};
export const langInfo = (path: string): Lang | undefined => LANGS[kindOf(path)];

export type LspState = { state: "starting" | "running" | "missing" | "error" | "stopped"; label: string; hint?: string };
export const useLsp = create<Record<string, LspState>>(() => ({}));
const setStatus = (key: string, s: LspState) => useLsp.setState({ [key]: s });
export const statusKey = (root: string, group: string) => `${root}::${group}`;

export const uriOf = (path: string) => "file://" + encodeURI(path);
export const pathOf = (uri: string) => decodeURI(uri.replace(/^file:\/\//, ""));

let displayHook: (path: string) => Promise<EditorView | null> = async () => null;
export function setDisplayHook(fn: typeof displayHook) { displayHook = fn; }

type FileUpdate = { file: WorkspaceFile; prevDoc: Text; changes: ChangeSet };
class TFile implements WorkspaceFile {
  constructor(public uri: string, public languageId: string, public version: number, public doc: Text, public view: EditorView) {}
  getView() { return this.view; }
}
export class TernWorkspace extends Workspace {
  files: TFile[] = [];
  private versions: Record<string, number> = Object.create(null);
  private next(uri: string) { return (this.versions[uri] = (this.versions[uri] ?? -1) + 1); }
  syncFiles(): readonly FileUpdate[] {
    const out: FileUpdate[] = [];
    for (const file of this.files) {
      const plugin = LSPPlugin.get(file.view);
      if (!plugin) continue;
      const changes: ChangeSet = plugin.unsyncedChanges;
      if (!changes.empty) {
        out.push({ changes, file, prevDoc: file.doc });
        file.doc = file.view.state.doc;
        file.version = this.next(file.uri);
        plugin.clear();
      }
    }
    return out;
  }
  openFile(uri: string, languageId: string, view: EditorView) {
    const old = this.getFile(uri);
    if (old) { this.files = this.files.filter((f) => f !== old); this.client.didClose(uri); }
    const f = new TFile(uri, languageId, this.next(uri), view.state.doc, view);
    this.files.push(f);
    this.client.didOpen(f);
  }
  closeFile(uri: string) {
    const f = this.getFile(uri);
    if (f) { this.files = this.files.filter((x) => x !== f); this.client.didClose(uri); }
  }
  updateFile(uri: string, update: TransactionSpec) { (this.getFile(uri) as TFile | null)?.view.dispatch(update); }
  async displayFile(uri: string): Promise<EditorView | null> { return displayHook(pathOf(uri)); }
}

const clients = new Map<string, Promise<LSPClient | null>>();
const live = new Map<string, LSPClient>();
let wired = false;
const handlers = new Map<string, Set<(m: string) => void>>();
const closers = new Map<string, () => void>();

async function wire() {
  if (wired) return; wired = true;
  await api.onLsp((e) => {
    if (e.msg !== undefined) handlers.get(e.id)?.forEach((h) => h(e.msg!));
    if (e.closed) closers.get(e.id)?.();
  });
}

async function start(root: string, info: Lang): Promise<LSPClient | null> {
  const key = statusKey(root, info.group);
  const miss = await api.lspAvailable(info.lang, root);
  if (miss) { setStatus(key, { state: "missing", label: info.label, hint: miss.replace("not-installed:", "") }); return null; }
  setStatus(key, { state: "starting", label: info.label });
  await wire();
  try { await api.lspStart(key, info.lang, root); }
  catch (e) { setStatus(key, { state: "error", label: info.label, hint: String(e) }); return null; }
  const initOpts = (await api.lspInitOptions(info.lang, root).catch(() => null)) ?? undefined;
  const subs = new Set<(m: string) => void>();
  handlers.set(key, subs);
  const client = new LSPClient({
    rootUri: "file://" + encodeURI(root), initializationOptions: initOpts, timeout: 20000, workspace: (c) => new TernWorkspace(c), extensions: languageServerExtensions(),
  }).connect({
    send: (m) => { api.lspSend(key, m).catch(() => {}); },
    subscribe: (h) => subs.add(h), unsubscribe: (h) => subs.delete(h),
  });
  live.set(key, client);
  closers.set(key, () => { live.delete(key); clients.delete(key); setStatus(key, { state: "stopped", label: info.label }); });
  client.initializing.then(() => setStatus(key, { state: "running", label: info.label })).catch((e) => setStatus(key, { state: "error", label: info.label, hint: String(e) }));
  return client;
}

/** CodeMirror extension that attaches this file to its language server (starting it on first use). Null when unsupported/unavailable. */
export async function lspExtensionFor(root: string, path: string): Promise<Extension | null> {
  const info = langInfo(path);
  if (!info) return null;
  const key = statusKey(root, info.group);
  let p = clients.get(key);
  if (!p) { p = start(root, info).catch(() => null); clients.set(key, p); }
  const client = await p;
  return client ? client.plugin(uriOf(path), info.langId) : null;
}

/** Stops every server of a project (used when a project sleeps or closes). */
export async function stopServers(root: string) {
  for (const key of [...clients.keys()].filter((k) => k.startsWith(root + "::"))) {
    live.get(key)?.disconnect(); live.delete(key); clients.delete(key); handlers.delete(key); closers.delete(key);
    await api.lspStop(key).catch(() => {});
    setStatus(key, { state: "stopped", label: useLsp.getState()[key]?.label ?? "" });
  }
}
export function hasServers(root: string) { return [...clients.keys()].some((k) => k.startsWith(root + "::")); }
export function resetStatus(root: string, group: string) { clients.delete(statusKey(root, group)); }
/** The server was installed (it is shared, in ~/.tern): let every project that was stuck on "not installed" / "error" try again. */
export function resetGroup(group: string): string[] {
  const roots: string[] = [];
  for (const k of [...clients.keys()]) {
    if (!k.endsWith("::" + group)) continue;
    const st = useLsp.getState()[k];
    if (st && (st.state === "missing" || st.state === "error")) { clients.delete(k); roots.push(k.slice(0, -(group.length + 2))); useLsp.setState((x) => { const { [k]: _gone, ...rest } = x as Record<string, unknown>; return rest as typeof x; }, true); }
  }
  return roots;
}
