import { useEffect, useRef, useState } from "react";
import "@xterm/xterm/css/xterm.css";
import type { Terminal } from "@xterm/xterm";
import { api, inTauri, Hist } from "../lib/api";
import { useStore, Project } from "../lib/store";
import { useCli, CliPane, termId, startPane, sendToCli, improveDraft } from "../lib/cli";
import { msgsFromTranscript } from "../lib/claude";
import { IMPROVE_PROMPT } from "./ClaudePanel";
import { ResumePicker } from "./ResumePicker";
import { Icon, ClaudeMark } from "./ui";
import { CliRich, CliContext, useSessionLog } from "./CliRich";

/** The Claude CLI view: the real interactive `claude`, split side by side, each with Tern's input bar under it. */
export function CliView({ p }: { p: Project }) {
  const { byRoot, add } = useCli(); const st = byRoot[p.root] ?? { panes: [] };
  const [hist, setHist] = useState<Hist[] | null>(null);
  useEffect(() => { if (!useCli.getState().byRoot[p.root]?.panes.length) add(p.root, p.root); }, [p.root, st.panes.length, add]);
  return (
    <section className="island cliview" aria-label="Claude CLI">
      <div className="clibar">
        <ClaudeMark s={16} /><b>Claude CLI</b><span className="mu">the real interactive claude, with Tern around it</span><span className="spacer" />
        <button className="chip" aria-label="New CLI session" title="A new session beside the others" onClick={() => add(p.root, p.root)}><Icon n="plus" s={13} /> Split · new session</button>
        <button className="chip" aria-label="Resume a session" title="Open an earlier conversation (also ones from the chat or a terminal)" onClick={() => api.claudeHistory(p.root).then(setHist).catch(() => setHist([]))}>Resume…</button>
      </div>
      <div className="cligrid">{st.panes.map((x) => <PaneView key={x.id} root={p.root} pane={x} focused={st.focus === x.id} multi={st.panes.length > 1} />)}</div>
      {hist && <ResumePicker hist={hist} onClose={() => setHist(null)} onPick={(h) => { setHist(null); add(p.root, p.root, { sid: h.id, title: h.title }); }} />}
    </section>
  );
}

const linked = new WeakSet<Terminal>();
/** file.ts:12 style paths in the CLI's output open in Tern's editor. */
function linkFiles(term: Terminal, cwd: string) {
  if (linked.has(term)) return; linked.add(term);
  const re = /(?:^|[\s('"`[])((?:~|\.{1,2})?\/?(?:[\w@.+-]+\/)*[\w@+-]+\.[A-Za-z][\w]{0,9})(?::(\d+))?/g;
  term.registerLinkProvider({
    provideLinks(y, cb) {
      const line = term.buffer.active.getLine(y - 1)?.translateToString(true) ?? ""; const out = [];
      for (const m of line.matchAll(re)) {
        const path = m[1]; if (!path.includes("/") && !/\.(tsx?|jsx?|mjs|rs|py|php|go|java|kt|swift|rb|css|scss|html|vue|json|ya?ml|toml|md|sql|sh)$/.test(path)) continue;
        const start = (m.index ?? 0) + m[0].indexOf(path), len = path.length + (m[2] ? m[2].length + 1 : 0);
        const abs = path.startsWith("/") ? path : path.startsWith("~") ? path : cwd + "/" + path.replace(/^\.\//, "");
        out.push({ range: { start: { x: start + 1, y }, end: { x: start + len, y } }, text: line.slice(start, start + len),
          activate: () => { void useStore.getState().openFile(abs, m[2] ? { line: +m[2] } : undefined).catch(() => useStore.getState().flash("Not a file here: " + path)); } });
      }
      cb(out);
    },
  });
}

function PaneView({ root, pane, focused, multi }: { root: string; pane: CliPane; focused: boolean; multi: boolean }) {
  const { close, restart, focus, rename, setRich } = useCli(); const [findOpen, setFindOpen] = useState(false);
  const log = useSessionLog(pane.cwd, pane.sid, !!pane.rich); const flash = useStore((s) => s.flash);
  const host = useRef<HTMLDivElement>(null); const ta = useRef<HTMLTextAreaElement>(null);
  const [text, setText] = useState(""); const [undo, setUndo] = useState<string | null>(null); const [busy, setBusy] = useState(false);
  const t = termId(pane);

  useEffect(() => {
    let ro: ResizeObserver | undefined; let dead = false;
    startPane(root, pane).then((i) => {
      if (dead || !host.current) return; host.current.replaceChildren(i.el); linkFiles(i.term, pane.cwd);
      const fit = () => { try { i.fit.fit(); void api.termResize(t, i.term.cols, i.term.rows); } catch { /* hidden */ } };
      fit(); ro = new ResizeObserver(fit); ro.observe(host.current);
    });
    return () => { dead = true; ro?.disconnect(); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [t]);
  useEffect(() => { if (focused) ta.current?.focus(); }, [focused]);
  useEffect(() => { // ⌘F (Tern's Find shortcut) in this view searches the focused pane's whole conversation
    const h = () => { if (!focused) return; if (!pane.rich) setRich(root, pane.id, true); setFindOpen(true); };
    window.addEventListener("tern:cli-find", h); return () => window.removeEventListener("tern:cli-find", h);
  }, [focused, pane.rich, pane.id, root, setRich]);
  useEffect(() => { const el = ta.current; if (!el) return; el.style.height = "auto"; el.style.height = Math.min(220, el.scrollHeight) + "px"; }, [text]);

  const send = () => {
    const v = text.trim(); if (!v) return; if (pane.ended) { flash("This session has ended — press ↻ to resume it"); return; }
    sendToCli(t, v); setText(""); setUndo(null);
    if (!pane.title && !v.startsWith("/")) rename(root, pane.id, v.slice(0, 40));
  };
  const improve = async () => {
    const v = text.trim(); if (!v || busy) return; setBusy(true);
    try { const r = await improveDraft(pane.cwd, pane.sid, IMPROVE_PROMPT + v); if (r) { setUndo(text); setText(r); } else flash("Improve returned nothing"); }
    catch (e) { flash("Improve failed: " + String(e).slice(0, 80)); } finally { setBusy(false); }
  };
  const toChat = async () => {
    const lines = await api.claudeTranscript(pane.cwd, pane.sid);
    if (!lines.length) { flash("Nothing to open yet — send a message first"); return; }
    close(root, pane.id); // stop the CLI first, so two programs never write to one session
    useStore.getState().resumeSession(pane.sid, pane.title || "CLI session", msgsFromTranscript(lines, pane.cwd), pane.cwd);
    useStore.setState({ center: "editor", showClaude: true });
  };
  /** With the box empty, the keys the CLI's own dialogs use go straight to it (↑ ↓ Enter Esc Tab ⇧Tab). */
  const passKey = (e: React.KeyboardEvent): string | null => {
    if (e.ctrlKey && !e.metaKey && e.key.toLowerCase() === "c") return "\x03";
    if (text) return null;
    if (e.metaKey || e.altKey || e.ctrlKey) return null;
    return ({ Enter: "\r", Escape: "\x1b", ArrowUp: "\x1b[A", ArrowDown: "\x1b[B", Tab: e.shiftKey ? "\x1b[Z" : "\t" } as Record<string, string>)[e.key] ?? null;
  };

  return (
    <div className={"clipane" + (focused && multi ? " focus" : "")} onMouseDownCapture={() => !focused && focus(root, pane.id)}
>
      <div className="cliphead">
        <span className="clititle" title={pane.sid}>{pane.title || "New session"}</span><span className="mu mono">{pane.sid.slice(0, 8)}</span>
        {pane.ended && <span className="clided">ended</span>}<span className="spacer" /><CliContext log={log} />
        <button className="iconbtn" aria-label="Search the conversation" title="Search the whole conversation (⌘F)" onClick={() => { if (!pane.rich) setRich(root, pane.id, true); setFindOpen(!findOpen); }}><Icon n="search" s={14} /></button>
        <button className={"chip" + (pane.rich ? " on" : "")} aria-pressed={!!pane.rich} aria-label="Rich view" title="Show this session richly beside the CLI: rendered text, tool cards and diffs, tokens per turn" onClick={() => { setRich(root, pane.id, !pane.rich); setFindOpen(false); }}>Rich</button>
        <button className="iconbtn" aria-label="Open in chat" title="Continue this conversation in Tern's chat view" onClick={toChat}><Icon n="chat" s={14} /></button>
        <button className="iconbtn" aria-label="Restart CLI" title="Restart claude with the same conversation (--resume)" onClick={() => restart(root, pane.id)}>↻</button>
        <button className="iconbtn" aria-label="Close CLI session" title="Close (the conversation stays; Resume… brings it back)" onClick={() => close(root, pane.id)}>✕</button>
      </div>
      <div className="clibody"><div className="cliterm" ref={host} />{pane.rich && <CliRich log={log} findOpen={findOpen} onCloseFind={() => setFindOpen(false)} />}</div>
      <div className="clicompose">
        <textarea ref={ta} rows={1} value={text} aria-label="Message the Claude CLI" spellCheck
          placeholder={pane.ended ? "Session ended — ↻ to resume" : "Message Claude…   (empty box: ↑ ↓ Enter Esc ⇧Tab go to the CLI · ⌥/⇧+Enter new line)"}
          onChange={(e) => setText(e.target.value)}
          onPaste={(e) => { if (Array.from(e.clipboardData.items).some((x) => x.type.startsWith("image/"))) { e.preventDefault(); void api.termWrite(t, "\x16"); flash("Image pasted into the CLI"); } }}
          onKeyDown={(e) => {
            if (e.metaKey && e.shiftKey && e.key.toLowerCase() === "i") { e.preventDefault(); void improve(); return; }
            const k = passKey(e); if (k) { e.preventDefault(); void api.termWrite(t, k); return; }
            if (e.key === "Enter" && (e.altKey || e.shiftKey) && !e.nativeEvent.isComposing) {
              e.preventDefault(); document.execCommand("insertText", false, "\n"); return; } // like typing it: caret and undo stay right
            if (e.key === "Enter" && !e.nativeEvent.isComposing) { e.preventDefault(); send(); }
          }} />
        {undo !== null ? <button className="chip" onClick={() => { setText(undo); setUndo(null); }}>↶ Original</button>
          : <button className="chip" aria-label="Improve" title="Rewrite into a clear prompt (⌘⇧I)" disabled={!text.trim() || busy} onClick={improve}>{busy ? "…" : "✨ Improve"}</button>}
        {inTauri && <button className="iconbtn" aria-label="Voice input" title="Dictate (macOS Dictation)" onClick={() => { ta.current?.focus(); setTimeout(() => api.startDictation().catch((e) => flash("Dictation could not start: " + e)), 50); }}>🎤</button>}
        <button className="primary" aria-label="Send to CLI" disabled={!text.trim()} onClick={send}>↵</button>
      </div>
    </div>
  );
}
