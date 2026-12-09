// xterm instances live here (not in a component) so output keeps flowing into a task's terminal while its panel is hidden.
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { api } from "./api";
import { copyText } from "./clipboard";

export interface Inst { term: Terminal; fit: FitAddon; el: HTMLDivElement }
export const insts = new Map<string, Inst>();
/** Where a terminal's keys go when it is not a PTY of its own (the CLI engine's screen); default: the terminal. */
export const writers = new Map<string, (d: string) => void>();
const backlog = new Map<string, string>();
const dead = new Set<string>();
const opened = new Set<string>();
/** Set by the store: copy-on-select setting, a toast, and the exit of a task process. */
export const hooks = { copyOnSelect: () => true, copied: () => {}, exit: (_id: string, _code: number | null) => {} };
let wired = false;


const css = (n: string) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
export const themeOf = () => ({ background: css("--island"), foreground: css("--tx"), cursor: css("--blue"), selectionBackground: css("--sel"),
  black: css("--term-black"), red: css("--red"), green: css("--green"), yellow: css("--amber"), blue: css("--blue"), magenta: css("--syn-kw"), cyan: css("--syn-type"), white: css("--tx") });
export const retheme = () => insts.forEach((i) => { i.term.options.theme = themeOf(); });

export async function wireTerms() {
  if (wired) return; wired = true;
  await api.onTerm((e) => {
    if (dead.has(e.id)) return;
    const i = insts.get(e.id);
    if (i && e.data) i.term.write(Uint8Array.from(atob(e.data), (c) => c.charCodeAt(0)));
    if (e.data && e.id.startsWith("clie:")) { // a CLI engine's screen: keep its latest output (≤1 MB) to replay when it is shown again
      const b = (backlog.get(e.id) ?? "") + atob(e.data); backlog.set(e.id, b.length > 1_000_000 ? b.slice(-600_000) : b);
    }
    if (e.exit) {
      i?.term.write(e.code != null && e.code !== 0 ? `\r\n\x1b[31m[exited with code ${e.code}]\x1b[0m\r\n` : "\r\n\x1b[2m[process exited]\x1b[0m\r\n");
      hooks.exit(e.id, e.code ?? null);
    }
  });
}

export function make(id: string): Inst {
  let i = insts.get(id);
  if (i) return i;
  dead.delete(id);
  const term = new Terminal({ fontFamily: '"JetBrains Mono Variable", Menlo, monospace', fontSize: 12.5, cursorBlink: true, theme: themeOf(), allowProposedApi: true, scrollback: 5000,
    // xterm's default is confirm() + window.open, which WKWebView blocks; open through Tauri instead.
    linkHandler: { activate: (_e, uri) => { api.openUrl(uri); }, allowNonHttpProtocols: false } });
  const fit = new FitAddon(); term.loadAddon(fit);
  term.loadAddon(new WebLinksAddon((_e, uri) => { api.openUrl(uri); }));
  const el = document.createElement("div"); el.style.cssText = "height:100%;width:100%";
  term.open(el);
  term.onData((d) => { const w = writers.get(id); if (w) w(d); else api.termWrite(id, d); });
  const bl = backlog.get(id); if (bl) term.write(Uint8Array.from(bl, (c) => c.charCodeAt(0))); // kept: the screen can be freed and shown again
  // Copy on select, like the CLI. getSelection() joins soft-wrapped rows and trims trailing blanks, so wrapping adds no line breaks.
  el.addEventListener("mouseup", () => setTimeout(() => {
    if (hooks.copyOnSelect() && term.hasSelection()) copyText(term.getSelection()).then((ok) => ok && hooks.copied());
  }, 0));
  i = { term, fit, el }; insts.set(id, i);
  return i;
}

/** An interactive login shell for a normal terminal tab (task tabs are started by the store instead). */
export function openShell(id: string, cwd: string) {
  const i = make(id);
  if (opened.has(id)) return i;
  opened.add(id);
  wireTerms().then(() => api.termOpen(id, cwd, i.term.cols || 80, i.term.rows || 24));
  return i;
}
export function note(id: string, text: string) { make(id).term.write(`\r\n\x1b[2m${text}\x1b[0m\r\n`); }
/** A screen that is shown again later (the CLI engine's): free its memory but keep receiving output for when it reopens. */
export const dropScreen = (id: string) => { insts.get(id)?.term.dispose(); insts.delete(id); };
export const dropTerm = (id: string) => { dead.add(id); opened.delete(id); insts.get(id)?.term.dispose(); insts.delete(id); };

/** The last `n` non-empty lines on a terminal's screen/scrollback (used to hand a failed task's output to Claude). */
export function tail(id: string, n = 80): string {
  const b = insts.get(id)?.term.buffer.active; if (!b) return "";
  const out: string[] = [];
  for (let i = b.length - 1; i >= 0 && out.length < n + 40; i--) out.push(b.getLine(i)?.translateToString(true) ?? "");
  const lines = out.reverse(); while (lines.length && !lines[lines.length - 1].trim()) lines.pop();
  return lines.slice(-n).join("\n");
}
