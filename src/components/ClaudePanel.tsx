import { useEffect, useRef, useState } from "react";
import { useStore, Project, Session, Split, paneIds, cwdOf } from "../lib/store";
import { AgentDiff } from "./AgentDiff";
import { Icon } from "./ui";
import { ResumePicker } from "./ResumePicker";
import { copyText, selectedText } from "../lib/clipboard";
import { api, Slash, Hist } from "../lib/api";
import { msgsFromTranscript, type Msg } from "../lib/claude";

const SRC_HINT: Record<string, string> = { skill: "Skill", user: "Your command", project: "Project command" };
const BUILTIN: Slash[] = [
  { name: "resume", desc: "Resume a past conversation in this project", source: "built-in" },
  { name: "clear", desc: "Start a fresh session", source: "built-in" },
  { name: "new", desc: "Start a fresh session", source: "built-in" },
];
// Interactive Claude Code commands that need the real terminal UI; they cannot run through `claude -p`.
const TERMINAL_ONLY = new Set(["compact", "model", "config", "cost", "init", "login", "logout", "mcp", "memory", "permissions", "status", "vim", "agents", "hooks", "ide", "doctor", "help", "bug", "context", "usage", "theme", "terminal-setup"]);

const EXT = "php|ts|tsx|js|jsx|mjs|py|rs|json|md|css|scss|html|vue|yml|yaml|toml|sql|sh|lock|blade|txt|env|xml|go|java|rb|c|h|cpp|swift|kt";
const FILE_BODY = `(?:\\.{0,2}/)?(?:[\\w@.+-]+/)*[\\w@.+-]+\\.(?:${EXT})(?::\\d+(?::\\d+)?)?`;
const FILE_ONLY = new RegExp(`^${FILE_BODY}$`);
/** Open a path Claude mentioned ("app/Foo.php", "src/a.ts:42", absolute paths) in Tern's editor. */
function openMention(raw: string) {
  const st = useStore.getState(); const proj = st.projects.find((x) => x.id === st.activeId); if (!proj) return;
  const m = /^(.*?)(?::(\d+)(?::(\d+))?)?$/.exec(raw)!;
  let path = m[1].replace(/^\.\//, "");
  if (!path.startsWith("/")) path = `${cwdOf(proj, proj.sessions.find((x) => x.id === proj.activeSession))}/${path}`; // relative to where Claude ran
  st.openFile(path, m[2] ? { line: Number(m[2]), col: m[3] ? Number(m[3]) : undefined } : undefined);
}
function FileLink({ path, code }: { path: string; code?: boolean }) {
  const inner = code ? <code>{path}</code> : path;
  return <a href="#" className="lnk file" title="Open in Tern" onClick={(e) => { e.preventDefault(); openMention(path); }}>{inner}</a>;
}
const TOKEN = new RegExp(`(\\*\\*[^*\\n]+\\*\\*|\`[^\`]+\`|\\[[^\\]]+\\]\\(https?:\\/\\/[^)\\s]+\\)|https?:\\/\\/[^\\s<>"'\`]+|${FILE_BODY})`);

function Link({ href, children }: { href: string; children: React.ReactNode }) {
  return <a href={href} className="lnk" onClick={(e) => { e.preventDefault(); api.openUrl(href); }}>{children}</a>;
}
function inline(para: string) {
  return para.split(TOKEN).map((s, k) => {
    if (s.startsWith("`") && s.endsWith("`") && s.length > 2) {
      const inner = s.slice(1, -1);
      return FILE_ONLY.test(inner) && (inner.includes("/") || /\.[a-z]+$/i.test(inner)) ? <FileLink key={k} path={inner} code /> : <code key={k}>{inner}</code>;
    }
    if (/^\*\*[^*]+\*\*$/.test(s)) return <strong key={k}>{s.slice(2, -2)}</strong>;
    const md = /^\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)$/.exec(s);
    if (md) return <Link key={k} href={md[2]}>{md[1]}</Link>;
    if (/^https?:\/\//.test(s)) { const m = /[.,;:!?)\]]+$/.exec(s); const url = m ? s.slice(0, -m[0].length) : s; return <span key={k}><Link href={url}>{url}</Link>{m ? m[0] : ""}</span>; }
    if (s && FILE_ONLY.test(s)) return <FileLink key={k} path={s} />;
    return s;
  });
}

function Para({ text }: { text: string }) {
  const lines = text.split("\n");
  const h = /^(#{1,4})\s+(.*)$/.exec(lines[0]);
  if (h && lines.length === 1) return <p className="h">{inline(h[2])}</p>;
  if (lines.every((l) => /^\s*[-*]\s+/.test(l))) return <ul>{lines.map((l, i) => <li key={i}>{inline(l.replace(/^\s*[-*]\s+/, ""))}</li>)}</ul>;
  if (lines.every((l) => /^\s*\d+[.)]\s+/.test(l))) return <ol>{lines.map((l, i) => <li key={i}>{inline(l.replace(/^\s*\d+[.)]\s+/, ""))}</li>)}</ol>;
  return <p>{lines.map((l, i) => <span key={i}>{i > 0 && <br />}{inline(l)}</span>)}</p>;
}
function Rich({ text, streaming }: { text: string; streaming?: boolean }) {
  const blocks = text.split(/```/);
  return (
    <div className={"ai" + (streaming ? " streaming" : "")}>
      {blocks.map((b, i) =>
        i % 2 ? <pre key={i}>{b.replace(/^\w*\n/, "")}</pre> : b.split(/\n{2,}/).map((para, j) => <Para key={`${i}-${j}`} text={para} />))}
    </div>
  );
}
function Tool({ m }: { m: Extract<Msg, { kind: "tool" }> }) {
  return (
    <div className="tool">
      <div className="trow2">
        {m.state === "run" ? <span className="spin" aria-label="running" /> : m.state === "err" ? <Icon n="x" s={13} c="var(--red)" /> : <Icon n="check" s={13} c="var(--green)" />}
        <b>{m.name}</b>{["Read", "Write", "Edit", "MultiEdit", "NotebookEdit"].includes(m.name) && m.summary ? <a href="#" className="tgt file" title="Open in Tern" onClick={(e) => { e.preventDefault(); openMention(m.summary); }}>{m.summary}</a> : <span className="tgt">{m.summary}</span>}
      </div>
      {m.diff && <div className="mini"><div className="del">− {m.diff.del}</div><div className="add">+ {m.diff.add}</div></div>}
    </div>
  );
}
function PaneHeader({ s, index, multi, onReview }: { s?: Session; index: number; multi: boolean; onReview: () => void }) {
  const { closeSession } = useStore();
  return (
    <div className="phead">
      {multi && <span className="grip" role="button" aria-label={`Drag pane ${index + 1}`} title="Drag onto another pane to swap">⠿</span>}
      <span className={s?.status === "working" ? "pulse" : "sdot"} style={{ background: STATUS[s?.status ?? "idle"] }} />
      <span className="ptitle">{s?.title ?? "No session"}</span>
      {s?.wt && <span className={"wtchip" + (s.wt.merged ? " merged" : "")} title={`Worktree on branch ${s.wt.branch}, cut from ${s.wt.base}`}>⎇ {s.wt.branch}</span>}
      <span className="spacer" />
      {s?.wt && <button className="chip" aria-label="Review and merge" onClick={onReview}>Review &amp; merge</button>}
      {multi && s && <span role="button" aria-label={`Close ${s.title}`} className="x" onClick={() => closeSession(s.id)}><Icon n="x" s={12} /></span>}
    </div>
  );
}
function FolderChip({ p, s }: { p: Project; s?: Session }) {
  const { setSessionCwd } = useStore();
  const [open, setOpen] = useState(false);
  if (!s) return null;
  const cwd = cwdOf(p, s);
  const label = s.wt ? "worktree" : cwd === p.root ? p.root.split("/").pop() : cwd.startsWith(p.root + "/") ? cwd.slice(p.root.length + 1) : cwd;
  const choose = async () => { setOpen(false); const r = await api.pickFolder(); if (r) setSessionCwd(s.id, r); };
  return (
    <span className="fchipwrap">
      <button className="chip folder" aria-label={`Working folder: ${cwd}`} title={s.wt ? `Runs in the worktree ${cwd}` : `Claude runs in ${cwd}. Click to change.`} disabled={!!s.wt || s.status === "working"} onClick={() => setOpen(!open)}>
        <Icon n="folder" s={13} />{label}
      </button>
      {open && <>
        <div className="menuscrim" onMouseDown={() => setOpen(false)} />
        <div className="fmenu" role="menu" aria-label="Working folder">
          <div className="fmh">Claude runs in</div>
          <button role="menuitem" className={cwd === p.root ? "on" : ""} onClick={() => { setSessionCwd(s.id, undefined); setOpen(false); }}><Icon n="folder" s={13} /><span className="fmt">{p.root.split("/").pop()}<small>{p.root}</small></span>{cwd === p.root && <span className="fmc">✓</span>}</button>
          {cwd !== p.root && <button role="menuitem" className="on"><Icon n="folder" s={13} /><span className="fmt">{cwd.split("/").pop()}<small>{cwd}</small></span><span className="fmc">✓</span></button>}
          <button role="menuitem" onClick={choose}><Icon n="plus" s={13} /><span className="fmt">Choose another folder…<small>starts a new conversation there</small></span></button>
        </div>
      </>}
    </span>
  );
}
function Checkpoint({ m, onFiles, onRestore }: { m: Extract<Msg, { kind: "checkpoint" }>; onFiles: () => void; onRestore: () => void }) {
  return (
    <div className={"cpoint" + (m.restored ? " restored" : "")} role="group" aria-label="Checkpoint">
      <span className="cpdot" />
      <button className="cplabel" onClick={onFiles} title="See exactly what changed this turn">{m.restored ? "Restored" : "Checkpoint"} · {m.files.length} file{m.files.length === 1 ? "" : "s"} changed</button>
      <span className="spacer" />
      <button className="cpbtn" onClick={onRestore} title={m.restored ? "Put the changes back" : "Roll the files back to how they were before this turn"}>{m.restored ? "Undo restore" : "Restore"}</button>
    </div>
  );
}
const STATUS: Record<string, string> = { working: "var(--clay)", done: "var(--green)", error: "var(--red)", idle: "var(--fa)" };

function SessionPane({ p, s, index, multi, focused }: { p: Project; s?: Session; index: number; multi: boolean; focused: boolean }) {
  const { newSession, setSession, send: sendTo, stop: stopSession, setCenter, setSessionMode, resumeSession, flash, settings, drafts, setDraft, restoreCheckpoint, wtMerge, wtDiscard } = useStore();
  const send = (t: string) => sendTo(t, s?.id);
  const stop = () => stopSession(s?.id);
  const [diff, setDiff] = useState<null | { title: string; a: string; b?: string; files: { path: string; code: string }[] }>(null);
  const draftKey = (s?.id ?? "new") + "@" + p.id;
  const text = drafts[draftKey] ?? "";
  const setText = (v: string) => setDraft(draftKey, v);
  const end = useRef<HTMLDivElement>(null);
  const lastLen = (() => { const m = s?.msgs[s.msgs.length - 1]; return m?.kind === "text" ? m.text.length : 0; })();
  useEffect(() => { end.current?.scrollIntoView({ block: "end" }); }, [s?.msgs.length, s?.status, lastLen]);
  const changed = Object.keys(p.git).length;
  const MODES = ["acceptEdits", "plan", "bypassPermissions"];
  const MODE_LABEL: Record<string, string> = { acceptEdits: "Auto-edit", plan: "Plan", bypassPermissions: "Full access" };
  const modeLabel = MODE_LABEL[s?.mode ?? "acceptEdits"];
  const toggleMode = () => {
    if (!s) return;
    const next = MODES[(MODES.indexOf(s.mode) + 1) % MODES.length];
    if (next === "bypassPermissions" && !confirm("Full access lets Claude run any command and edit any file without asking. Continue?")) return;
    setSessionMode(next, s.id);
  };
  const [cmds, setCmds] = useState<Slash[]>([]);
  const [hist, setHist] = useState<Hist[] | null>(null);
  const [sel, setSel] = useState(0);
  const [dismissed, setDismissed] = useState(false);
  useEffect(() => { api.claudeSlash(p.root).then(setCmds).catch(() => setCmds([])); }, [p.root]);
  const q = /^\/(\S*)$/.exec(text)?.[1]?.toLowerCase();
  const all = [...BUILTIN, ...cmds.filter((c) => !BUILTIN.some((b) => b.name === c.name))];
  const items = q === undefined || dismissed ? [] : [...all.filter((c) => c.name.toLowerCase().startsWith(q)), ...all.filter((c) => !c.name.toLowerCase().startsWith(q) && c.name.toLowerCase().includes(q))].slice(0, 12);
  useEffect(() => { setSel(0); setDismissed(false); }, [q]);
  useEffect(() => { document.querySelector(".slashmenu .smi.on")?.scrollIntoView({ block: "nearest" }); }, [sel]);
  const openResume = () => { setText(""); api.claudeHistory(cwdOf(p, s)).then((h) => setHist(h)).catch(() => setHist([])); };
  const loadHist = async (h: Hist) => {
    setHist(null);
    const folder = cwdOf(p, s);
    const lines = await api.claudeTranscript(folder, h.id);
    resumeSession(h.id, h.title, msgsFromTranscript(lines, folder), folder);
  };
  const run = (name: string, rest = "") => {
    if (name === "resume") return openResume();
    if (name === "clear" || name === "new") { setText(""); newSession(); return; }
    if (TERMINAL_ONLY.has(name) && !cmds.some((c) => c.name === name)) { flash(`/${name} is an interactive Claude Code command — run it in the terminal`); return; }
    send(`/${name}${rest ? " " + rest : ""}`); setText("");
  };
  const submit = () => {
    const t = text.trim(); if (!t) return;
    if (t.startsWith("/")) { const [w, ...r] = t.slice(1).split(/\s+/); return run(w, r.join(" ")); }
    send(text); setText("");
  };
  const pick = (c: Slash) => { if (["resume", "clear", "new"].includes(c.name)) run(c.name); else setText(`/${c.name} `); };
  return (
    <div className={"pane" + (focused ? " focus" : "") + (multi ? " multi" : "")} data-pane={index} onMouseDownCapture={() => { if (s && !focused) setSession(s.id); }}
      onKeyDownCapture={(e) => { if (e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === "c" && s?.status === "working") { e.preventDefault(); e.stopPropagation(); stop(); } }}>
      {multi || s?.wt ? <PaneHeader s={s} index={index} multi={multi} onReview={() => s?.wt && setDiff({ title: `${s.wt.branch} → ${s.wt.base}`, a: s.wt.baseSha, files: [] })} /> : null}
      {hist && <ResumePicker hist={hist} onPick={loadHist} onClose={() => setHist(null)} />}
      {diff && s && <AgentDiff cwd={cwdOf(p, s)} {...diff} onClose={() => setDiff(null)} wt={s.wt ? { base: s.wt.base, branch: s.wt.branch, merged: !!s.wt.merged, merge: () => wtMerge(s.id), discard: () => { setDiff(null); wtDiscard(s.id); } } : undefined} />}
      <div className="stream" onMouseUp={(e) => {
        if (!settings.copyOnSelect) return;
        const el = e.currentTarget;
        setTimeout(() => { const t = selectedText(el); if (t) copyText(t).then((ok) => ok && flash("Copied")); }, 0);
      }}>
        {!s && <div className="empty"><div><div className="big">Claude</div><div>Start a session. Each session is its own Claude Code process in <b>{p.name}</b>.</div><button className="primary" onClick={() => newSession()}>New session</button></div></div>}
        {s?.msgs.map((m, i) => m.kind === "user" ? <div key={i} className="user">{m.text}</div> : m.kind === "text" ? <Rich key={i} text={m.text} streaming={m.streaming} /> : m.kind === "tool" ? <Tool key={i} m={m} /> : m.kind === "checkpoint" ? <Checkpoint key={i} m={m} onFiles={() => setDiff({ title: "This turn", a: m.before, b: m.after, files: m.files })} onRestore={() => s && restoreCheckpoint(s.id, i)} /> : <div key={i} className="err">{m.text}</div>)}
        {s?.status === "working" && <div className="thinking"><span className="spin" /> Working…</div>}
        <div ref={end} />
      </div>
      <div className="dock">
        {!hist && items.length > 0 && <div className="slashmenu" role="listbox" aria-label="Commands">
          <div className="smlist">
            {items.map((c, i) => <button key={c.name} role="option" aria-selected={i === sel} className={"smi" + (i === sel ? " on" : "")} onMouseMove={() => setSel(i)} onMouseDown={(e) => e.preventDefault()} onClick={() => pick(c)}>
              <span className="sicon">/</span>
              <span className="stext"><span className="sname">{c.name}</span><span className="sdesc">{c.desc || SRC_HINT[c.source] || "Custom command"}</span></span>
              <span className="sbadge">{c.source}</span></button>)}
          </div>
          <div className="smfoot"><span><kbd>↑↓</kbd> navigate</span><span><kbd>⏎</kbd> select</span><span><kbd>esc</kbd> close</span><span className="spacer" /><span>{items.length} command{items.length > 1 ? "s" : ""}</span></div>
        </div>}
        {changed > 0 && (!multi || focused) && <div className="changes"><Icon n="diff" c="var(--clay)" /><span>{changed} file{changed > 1 ? "s" : ""} changed</span><button className="primary" onClick={() => setCenter("review")}>Review</button></div>}
        <div className="composer">
          <textarea aria-label="Ask Claude" placeholder="Ask Claude…" value={text} onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (items.length) {
                if (e.key === "ArrowDown") { e.preventDefault(); setSel((sel + 1) % items.length); return; }
                if (e.key === "ArrowUp") { e.preventDefault(); setSel((sel - 1 + items.length) % items.length); return; }
                if (e.key === "Escape") { e.preventDefault(); setDismissed(true); return; }
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey && items[sel].name !== q)) { e.preventDefault(); pick(items[sel]); return; }
              }
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); submit(); }
            }} />
          <div className="crow">
            <FolderChip p={p} s={s} />
            <button className={"chip" + (s?.mode === "bypassPermissions" ? " mode-warn" : "")} onClick={toggleMode} title="Cycle permission mode: Auto-edit → Plan → Full access" aria-label={`Permission mode: ${modeLabel}`}><Icon n="pencil" s={13} />{modeLabel}</button>
            <span className="spacer" />
            {s?.cost != null && <span className="cost" title="Cost of this session so far (reported by Claude Code)">${s.cost < 0.01 ? "<0.01" : s.cost.toFixed(2)}{s.lastMs ? ` · ${(s.lastMs / 1000).toFixed(0)}s last` : ""}</span>}
            {s?.status === "working"
              ? <button className="send stopb" aria-label="Stop" onClick={() => stop()}><Icon n="stop" s={14} c="#1a0f0a" /></button>
              : <button className="send" aria-label="Send" onClick={submit}><Icon n="up" c="#1a0f0a" /></button>}
          </div>
        </div>
      </div>
    </div>
  );
}

const SPLITS: { id: Split; label: string; icon: React.ReactElement }[] = [
  { id: "1", label: "Single pane", icon: <svg width="18" height="14" viewBox="0 0 18 14"><rect x="1.5" y="1.5" width="15" height="11" rx="2.5" /></svg> },
  { id: "2c", label: "Two side by side", icon: <svg width="18" height="14" viewBox="0 0 18 14"><rect x="1.5" y="1.5" width="15" height="11" rx="2.5" /><path d="M9 1.5v11" /></svg> },
  { id: "2r", label: "Two stacked", icon: <svg width="18" height="14" viewBox="0 0 18 14"><rect x="1.5" y="1.5" width="15" height="11" rx="2.5" /><path d="M1.5 7h15" /></svg> },
  { id: "3", label: "Three: two on top, one below", icon: <svg width="18" height="14" viewBox="0 0 18 14"><rect x="1.5" y="1.5" width="15" height="11" rx="2.5" /><path d="M1.5 7h15M9 1.5V7" /></svg> },
  { id: "4", label: "Four panes", icon: <svg width="18" height="14" viewBox="0 0 18 14"><rect x="1.5" y="1.5" width="15" height="11" rx="2.5" /><path d="M1.5 7h15M9 1.5v11" /></svg> },
];

export function ClaudePanel({ p }: { p: Project }) {
  const { newSession, newWorktreeSession, setSession, closeSession, setSplit, swapPanes, layout, setLayout } = useStore();
  const canMax = layout.claudeDock === "side" && p.tabs.length > 0;
  const ids = paneIds(p);
  const shown = new Set(ids);
  const grid = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<null | { from: number; x: number; y: number; over: number; title: string }>(null);
  // Drag a pane by its header onto another pane to swap them (pointer events: no HTML5 DnD, which WKWebView + Tauri handle badly).
  const startDrag = (from: number, e: React.PointerEvent, title: string) => {
    if (e.button !== 0) return;
    const sx = e.clientX, sy = e.clientY; let active = false;
    const hit = (x: number, y: number) => { const el = document.elementFromPoint(x, y)?.closest<HTMLElement>("[data-pane]"); return el ? Number(el.dataset.pane) : -1; };
    const move = (ev: PointerEvent) => {
      if (!active && Math.hypot(ev.clientX - sx, ev.clientY - sy) < 6) return;
      active = true; setDrag({ from, x: ev.clientX, y: ev.clientY, over: hit(ev.clientX, ev.clientY), title });
    };
    const up = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up);
      if (active) { const to = hit(ev.clientX, ev.clientY); if (to >= 0 && to !== from) swapPanes(from, to); }
      setDrag(null);
    };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", up);
  };
  return (
    <section className="island claude">
      <div className="stabs" role="tablist">
        {p.sessions.map((x) => (
          <button key={x.id} role="tab" aria-selected={x.id === p.activeSession} className={"stab" + (x.id === p.activeSession ? " active" : "") + (shown.has(x.id) ? " shown" : "")} onClick={() => setSession(x.id)} title={x.wt ? `Worktree ${x.wt.branch}` : x.title}>
            <span className={x.status === "working" ? "pulse" : "sdot"} style={{ background: STATUS[x.status] }} />
            {x.wt && <span className="wtmark" aria-label="Worktree session">⎇</span>}
            <span className="stitle">{x.title}</span>{x.unread && <span className="count">•</span>}
            <span role="button" aria-label={`Close ${x.title}`} className="x" onClick={(e) => { e.stopPropagation(); closeSession(x.id); }}><Icon n="x" s={12} /></span>
          </button>
        ))}
        <button className="iconbtn" aria-label="New session" title="New session" onClick={() => newSession()}><Icon n="plus" /></button>
        <button className="iconbtn wtbtn" aria-label="New worktree session" title="New session in its own git worktree (safe to run in parallel)" onClick={() => newWorktreeSession()}>⎇</button>
        <span className="spacer" />
        <div className="splitpick" role="group" aria-label="Pane layout">
          {SPLITS.map((o) => <button key={o.id} className={"sp" + (p.split === o.id ? " on" : "")} aria-label={o.label} aria-pressed={p.split === o.id} title={o.label} onClick={() => setSplit(o.id)}>{o.icon}</button>)}
        </div>
        {canMax && <button className="iconbtn" aria-label={layout.claudeMax ? "Restore the editor" : "Make Claude full width"} title={layout.claudeMax ? "Show the editor again" : "Full width"} onClick={() => setLayout({ claudeMax: !layout.claudeMax })}><Icon n={layout.claudeMax ? "shrink" : "expand"} /></button>}
        <button className="iconbtn" aria-label={layout.claudeDock === "side" ? "Dock Claude at the bottom" : "Dock Claude at the side"} title={layout.claudeDock === "side" ? "Move to bottom" : "Move to side"}
          onClick={() => setLayout({ claudeDock: layout.claudeDock === "side" ? "bottom" : "side" })}><Icon n={layout.claudeDock === "side" ? "dockbottom" : "dockside"} /></button>
      </div>
      <div ref={grid} className={"pgrid s" + p.split + (drag ? " dragging" : "")}>
        {(ids.length ? ids : [undefined]).map((id, i) => {
          const s = p.sessions.find((x) => x.id === id);
          return <div key={id ?? "none"} className={"pcell c" + i + (drag && drag.over === i && drag.from !== i ? " dropto" : "") + (drag?.from === i ? " lifted" : "")} style={{ gridArea: "abcd"[i] }} data-pane={i} onPointerDownCapture={(e) => { const h = (e.target as HTMLElement).closest(".phead .grip"); if (h) startDrag(i, e, s?.title ?? "Session"); }}>
            <SessionPane p={p} s={s} index={i} multi={ids.length > 1} focused={s?.id === p.activeSession} />
            {drag && drag.over === i && drag.from !== i && <div className="dropmsg">Swap here</div>}
          </div>;
        })}
      </div>
      {drag && <div className="dragghost" style={{ left: drag.x + 12, top: drag.y + 8 }}>{drag.title}</div>}
    </section>
  );
}
