// The Claude CLI view: the real interactive `claude` in terminals, side by side, with Tern's input bar.
// Each pane is one Claude Code session; Tern starts it with --session-id (new) or --resume (existing), so the same
// conversation can move between this view and the chat.
import { create } from "zustand";
import { api } from "./api";
import { openCommand, dropTerm, onExit } from "./terms";

export interface CliPane { id: string; sid: string; title: string; cwd: string; gen: number; ended?: boolean; rich?: boolean }
interface ProjCli { panes: CliPane[]; focus?: string }
interface CliState {
  byRoot: Record<string, ProjCli>;
  add: (root: string, cwd: string, o?: { sid?: string; title?: string }) => string;
  close: (root: string, id: string) => void;
  restart: (root: string, id: string) => void;
  focus: (root: string, id: string) => void;
  rename: (root: string, id: string, title: string) => void;
  setEnded: (root: string, id: string, ended: boolean) => void;
  setRich: (root: string, id: string, rich: boolean) => void;
}

const KEY = "tern.cli.v1";
const uuid = () => crypto.randomUUID();
const load = (): Record<string, ProjCli> => { try { return JSON.parse(localStorage.getItem(KEY) ?? "{}") ?? {}; } catch { return {}; } };
const save = (b: Record<string, ProjCli>) => { try { localStorage.setItem(KEY, JSON.stringify(b)); } catch { /* quota */ } };
export const termId = (p: CliPane) => `cli-${p.id}-${p.gen}`;
const q = (s: string) => `'${s.replace(/'/g, "'\\''")}'`;

/** Whether Claude Code has a saved conversation for this session yet (decides --resume vs --session-id). */
export const hasConversation = async (cwd: string, sid: string) => { try { return (await api.claudeTranscript(cwd, sid)).length > 0; } catch { return false; } };

export const useCli = create<CliState>((set, get) => {
  const patch = (root: string, f: (p: ProjCli) => ProjCli) => { const b = { ...get().byRoot, [root]: f(get().byRoot[root] ?? { panes: [] }) }; set({ byRoot: b }); save(b); };
  return {
    byRoot: load(),
    add: (root, cwd, o) => {
      const open = o?.sid && get().byRoot[root]?.panes.find((x) => x.sid === o.sid);
      if (open) { get().focus(root, open.id); return open.id; }
      const pane: CliPane = { id: uuid().slice(0, 8), sid: o?.sid ?? uuid(), title: o?.title ?? "", cwd, gen: 0 };
      patch(root, (p) => ({ panes: [...p.panes, pane], focus: pane.id }));
      return pane.id;
    },
    close: (root, id) => {
      const pane = get().byRoot[root]?.panes.find((x) => x.id === id); if (pane) stopTerm(pane);
      patch(root, (p) => { const panes = p.panes.filter((x) => x.id !== id); return { panes, focus: p.focus === id ? panes[panes.length - 1]?.id : p.focus }; });
    },
    restart: (root, id) => {
      const pane = get().byRoot[root]?.panes.find((x) => x.id === id); if (pane) stopTerm(pane);
      patch(root, (p) => ({ ...p, panes: p.panes.map((x) => (x.id === id ? { ...x, gen: x.gen + 1, ended: false } : x)) }));
    },
    focus: (root, id) => patch(root, (p) => ({ ...p, focus: id })),
    rename: (root, id, title) => patch(root, (p) => ({ ...p, panes: p.panes.map((x) => (x.id === id ? { ...x, title } : x)) })),
    setEnded: (root, id, ended) => patch(root, (p) => ({ ...p, panes: p.panes.map((x) => (x.id === id ? { ...x, ended } : x)) })),
    setRich: (root, id, rich) => patch(root, (p) => ({ ...p, panes: p.panes.map((x) => (x.id === id ? { ...x, rich } : x)) })),
  };
});

function stopTerm(p: CliPane) { const t = termId(p); onExit.delete(t); void api.termClose(t).catch(() => {}); dropTerm(t); }

/** Start (or attach to) the real `claude` for a pane. */
export async function startPane(root: string, p: CliPane) {
  const t = termId(p);
  onExit.set(t, () => useCli.getState().setEnded(root, p.id, true));
  const resume = await hasConversation(p.cwd, p.sid);
  return openCommand(t, p.cwd, resume ? `claude --resume ${q(p.sid)}` : `claude --session-id ${q(p.sid)}`);
}

/** Send a message as if typed into the CLI and Enter pressed. Several lines go as one paste, like pasting in a terminal. */
export function sendToCli(t: string, text: string) {
  const body = text.includes("\n") ? `\x1b[200~${text}\x1b[201~` : text;
  void api.termWrite(t, body).then(() => setTimeout(() => void api.termWrite(t, "\r"), 80));
}

/** One-shot rewrite of a draft (✨ Improve), using a throwaway copy of this session for context when it has one. */
export async function improveDraft(cwd: string, sid: string, prompt: string) {
  const ctx = (await hasConversation(cwd, sid)) ? `--resume ${q(sid)} --fork-session ` : "";
  const out = await api.shellExec(cwd, `claude -p ${ctx}--no-session-persistence ${q(prompt)} </dev/null 2>/dev/null`);
  return out.trim().replace(/^```\w*\n?|\n?```$/g, "").trim();
}
