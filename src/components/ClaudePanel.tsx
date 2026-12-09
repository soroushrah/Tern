import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useStore, Project, Session, Split, paneIds, cwdOf, ctl, warmSession } from "../lib/store";
import { recommendedOption, endsWithQuestion, SUGGEST_PROMPT } from "../lib/suggest";
import { caretNear, onText } from "../lib/caret";
import { make as makeTerm, writers as termWriters, dropScreen as dropCliScreen } from "../lib/terms";
/** Screens that read Claude's -p control channel: with the CLI engine the CLI's own version opens in the drawer instead. */
const CLI_OWN_SCREENS = new Set<string>(["mcp", "status", "side", "workspace", "ultra", "remote", "chrome", "skills", "rewind"]);
/** The real CLI behind a CLI-engine session: its own dialogs, menus and start screens, with the keyboard. */
function CliDrawer({ sid, why, onClose }: { sid: string; why: string | null; onClose: () => void }) {
  const host = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const id = "clie:" + sid; termWriters.set(id, (d) => { void api.clieKeys(sid, d); });
    const i = makeTerm(id); const h = host.current; if (!h) return;
    h.replaceChildren(i.el);
    const fit = () => { try { i.fit.fit(); void api.clieResize(sid, i.term.cols, i.term.rows); } catch { /* hidden */ } };
    fit(); i.term.focus(); const ro = new ResizeObserver(fit); ro.observe(h);
    // closed: give its memory back (screen + history); opened again, the CLI redraws its screen after the resize above
    return () => { ro.disconnect(); dropCliScreen(id); };
  }, [sid]);
  return <div className="clidrawer" role="dialog" aria-label="CLI screen">
    <div className="clidhead"><button className="chip" aria-label="Back to chat" onClick={onClose}>← Back to chat</button><Icon n="term" s={13} /><b>Claude CLI</b><span className="mu">{why !== null ? `${why || "It is asking something the chat cannot show"} — answer here; this closes by itself when Claude goes on` : "the real CLI behind this chat"}</span><span className="spacer" /><button className="iconbtn" aria-label="Close CLI screen" onClick={onClose}>✕</button></div>
    <div className="clidterm" ref={host} />
  </div>;
}
export const IMPROVE_PROMPT = "Rewrite the draft message below into a clear, correct prompt for you (Claude Code) to act on in this project. Fix grammar and spelling. Make it precise, the way a senior engineer would ask: the goal, the relevant files or context you already know from this session (only if clearly relevant), constraints, and what done looks like. Keep the user's intent, language and every specific (names, paths, numbers, commands). Do not invent requirements and do not answer or do the task. Keep it about as short as the task needs. Reply with ONLY the rewritten prompt text: no preamble, no quotes, no code fences.\n\nDraft:\n";
import { AgentDiff } from "./AgentDiff";
import { Icon, ClaudeMark } from "./ui";
import { ResumePicker } from "./ResumePicker";
import { copyText, selectedText } from "../lib/clipboard";
import { api, inTauri, Slash, Hist } from "../lib/api";
import { Rich } from "./Markdown";
import { fmtK, SidCtx, Elapsed } from "./chat";
import { TaskView } from "./ClaudeScreens";
import { OpenAgent, ExpandAll, AgentView, collectAgents, ToolCard, PermCard, AskCard, PlanCard, TurnFooter, TodoPanel, ContextRing, Thinking, fmtCost, pct, untilReset } from "./chat";
import { ClaudeScreen, SCREEN_CMDS, Screen, ModelChoice, EffortChoice } from "./ClaudeScreens";
import { msgsFromTranscript, type Msg } from "../lib/claude";

const SRC_HINT: Record<string, string> = { skill: "Skill", user: "Your command", project: "Project command" };
const BUILTIN: Slash[] = [
  { name: "resume", desc: "Resume a past conversation in this project", source: "built-in" },
  { name: "clear", desc: "Start a fresh session", source: "built-in" },
  { name: "new", desc: "Start a fresh session", source: "built-in" },
  { name: "compact", desc: "Summarize the conversation to free context", source: "built-in" },
  { name: "model", desc: "Choose the model", source: "built-in" },
  { name: "mcp", desc: "MCP servers and their state", source: "built-in" },
  { name: "agents", desc: "Available sub-agents", source: "built-in" },
  { name: "skills", desc: "Available skills", source: "built-in" },
  { name: "plugins", desc: "Installed plugins", source: "built-in" },
  { name: "usage", desc: "Plan usage and resets", source: "built-in" },
  { name: "context", desc: "Context window fill", source: "built-in" },
  { name: "cost", desc: "Tokens and cost of this session", source: "built-in" },
  { name: "status", desc: "Model, folder, session", source: "built-in" },
  { name: "memory", desc: "Edit CLAUDE.md", source: "built-in" },
  { name: "help", desc: "What you can do here", source: "built-in" },
  { name: "rename", desc: "Rename this session", source: "built-in" },
  { name: "effort", desc: "Choose how hard Claude thinks", source: "built-in" },
  { name: "copy", desc: "Copy the whole conversation", source: "built-in" },
  { name: "export", desc: "Save the conversation as Markdown", source: "built-in" },
  { name: "diff", desc: "Review the files Claude changed", source: "built-in" },
  { name: "config", desc: "Claude settings (model, style, env…)", source: "built-in" },
  { name: "permissions", desc: "Allow / ask / deny rules", source: "built-in" },
  { name: "hooks", desc: "Commands that run around tool calls", source: "built-in" },
  { name: "doctor", desc: "Check install, sign-in, settings, MCP", source: "built-in" },
  { name: "login", desc: "Sign in to Anthropic", source: "built-in" },
  { name: "logout", desc: "Sign out", source: "built-in" },
  { name: "output-style", desc: "How Claude writes", source: "built-in" },
  { name: "theme", desc: "Dark / light, fonts, size, vim keys", source: "built-in" },
  { name: "add-dir", desc: "Give Claude another folder", source: "built-in" },
  { name: "rewind", desc: "Go back to an earlier message", source: "built-in" },
  { name: "vim", desc: "Toggle vim keys in the message box", source: "built-in" },
  { name: "color", desc: "Colour this session's tab", source: "built-in" },
  { name: "focus", desc: "Hide tool calls, read just the answers", source: "built-in" },
  { name: "reload-plugins", desc: "Restart Claude to reload plugins and settings", source: "built-in" },
  { name: "terminal", desc: "Continue this conversation in the interactive Claude Code CLI (terminal panel) — e.g. for Artifacts", source: "built-in" },
  { name: "restart", desc: "Restart Claude for this session (same conversation; reloads tools, MCP, settings)", source: "built-in" },
  { name: "bug", desc: "Report a problem to Anthropic", source: "built-in" },
  { name: "ide", desc: "About the IDE connection", source: "built-in" },
  { name: "btw", desc: "Ask a side question without interrupting", source: "built-in" },
  { name: "changes", desc: "Files Claude changed, with line counts", source: "built-in" },
  { name: "ultrareview", desc: "Cloud multi-agent review of this branch", source: "built-in" },
  { name: "remote-control", desc: "Let the Claude app continue this session", source: "built-in" },
  { name: "chrome", desc: "Claude in Chrome (browser control)", source: "built-in" },
  { name: "expand", desc: "Show every tool call and thought (Ctrl+O)", source: "built-in" },
];
// Interactive Claude Code commands that need the real terminal UI; they cannot run through `claude -p`.
const TERMINAL_ONLY = new Set<string>([]);

/** What Claude is doing right now, exactly — the running command, the file being written, thinking — never a generic "working". */
function ActivityLine({ s }: { s: Session }) {
  const last = [...s.msgs].reverse().find((m) => m.kind !== "turn");
  const running = (() => { const walk = (l: Msg[]): Extract<Msg, { kind: "tool" }> | undefined => { for (let i = l.length - 1; i >= 0; i--) { const m = l[i]; if (m.kind === "tool") { const k = m.kids && walk(m.kids); if (k) return k; if (m.state === "run" && !m.agent) return m; } } return undefined; }; return walk(s.msgs); })();
  if (s.status === "waiting") return <div className="thinking act">⏸ Waiting for your answer above</div>;
  if (s.compacting) return <div className="thinking act"><span className="spin" /> Compacting the conversation…</div>;
  if (last?.kind === "text" && last.streaming) return null; // the words are appearing — no loader needed
  if (running) return <div className="thinking act"><span className="spin" /> {running.name === "Bash" ? "Running" : running.name === "Read" ? "Reading" : running.name === "Write" || running.name === "Edit" ? "Writing" : "Using"} <b>{running.name}</b> <code className="actcmd">{running.summary}</code> <Elapsed t0={running.t0} /></div>;
  if (last?.kind === "thinking" && last.streaming) return null; // its text is on screen
  return <div className="thinking act"><span className="spin" /> {s.thinkingTokens ? `Thinking · ${s.thinkingTokens} tokens` : "Waiting for the model…"}</div>;
}
function PaneHeader({ s, index, multi, onReview }: { s?: Session; index: number; multi: boolean; onReview: () => void }) {
  const { closeSession } = useStore();
  return (
    <div className="phead">
      {multi && <span className="grip" role="button" aria-label={`Drag pane ${index + 1}`} title="Drag onto another pane to swap">⠿</span>}
      <span className={s?.status === "working" || s?.status === "waiting" ? "pulse" : "sdot"} style={{ background: STATUS[s?.status ?? "idle"] }} />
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
const STATUS: Record<string, string> = { working: "var(--clay)", waiting: "var(--amber, #e6b450)", done: "var(--green)", error: "var(--red)", idle: "var(--fa)" };

function SessionPane({ p, s, index, multi, focused }: { p: Project; s?: Session; index: number; multi: boolean; focused: boolean }) {
  const { newSession, setSession, send: sendTo, stop: stopSession, setCenter, setSessionMode, setModel, setEffort, restartSession, setColor, backgroundTool, sendNow, renameSession, resumeSession, flash, settings, drafts, setDraft, restoreCheckpoint, wtMerge, wtDiscard, answerCard, unqueue, dismissSuggestion, forkSession } = useStore();
  const rate = useStore((x) => x.rate);
  const send = (t: string) => { const im = imgs; setImgs([]); return sendTo(t, s?.id, im.length ? { images: im } : undefined); };
  const stop = () => stopSession(s?.id);
  const [diff, setDiff] = useState<null | { title: string; a: string; b?: string; files: { path: string; code: string }[] }>(null);
  const draftKey = (s?.id ?? "new") + "@" + p.id;
  const text = drafts[draftKey] ?? "";
  const setText = (v: string) => setDraft(draftKey, v);
  const end = useRef<HTMLDivElement>(null);
  const [screen, setScreen] = useState<Screen | null>(null); const [picker, setPicker] = useState<"model" | "effort" | null>(null);
  const histIdx = useRef(-1); const histDraft = useRef("");
  const sentHistory = (): string[] => { const out: string[] = []; for (const m of s?.msgs ?? []) if (m.kind === "user" && m.text.trim() && out[out.length - 1] !== m.text) out.push(m.text); return out; }; // each session keeps its own history
  useEffect(() => { histIdx.current = -1; histDraft.current = ""; }, [s?.id]);
  const [find, setFind] = useState<string | null>(null); const [findOnly, setFindOnly] = useState(false);
  const [hits, setHits] = useState<{ n: number; cur: number }>({ n: 0, cur: 0 }); const hitRanges = useRef<Range[]>([]); const findInput = useRef<HTMLInputElement>(null);
  const [agentId, setAgentId] = useState<string | null>(null);
  const [hideChanged, setHideChanged] = useState(0);
  const [showDone, setShowDone] = useState(false);
  const taRef = useRef<HTMLTextAreaElement>(null);
  const [expandAll, setExpandAll] = useState(false);
  const [focusMode, setFocusMode] = useState(false);
  const [listening, setListening] = useState(false); const rec = useRef<{ stop: () => void } | null>(null);
  /** Dictate into the box (WebKit speech recognition). Where the webview has none, say how to use macOS Dictation instead. */
  const toggleVoice = () => {
    if (listening) { rec.current?.stop(); return; }
    const SR = (window as unknown as { SpeechRecognition?: new () => any; webkitSpeechRecognition?: new () => any }); const Ctor = SR.SpeechRecognition ?? SR.webkitSpeechRecognition;
    document.querySelector<HTMLTextAreaElement>(".pane.focus textarea[aria-label='Ask Claude']")?.focus();
    // In the app, use macOS Dictation directly: WKWebView's web speech engine is refused in an app window
    if (inTauri) { setTimeout(() => api.startDictation().then(() => flash("Listening (macOS Dictation): speak, then press Esc or Fn to stop"), (e) => flash("Dictation could not start: " + e + ". Turn it on in System Settings → Keyboard → Dictation")), 50); return; }
    if (!Ctor) { flash("No speech engine in this window — press Fn twice to use macOS Dictation in the box"); return; }
    const r = new Ctor(); r.continuous = true; r.interimResults = true; r.lang = navigator.language || "en-US";
    const base = useStore.getState().drafts[draftKey] ?? ""; let committed = "";
    r.onresult = (e: any) => { let interim = ""; for (let i = e.resultIndex; i < e.results.length; i++) { const t = e.results[i][0].transcript; if (e.results[i].isFinal) committed += t; else interim += t; } setText(base + (base && !/\s$/.test(base) ? " " : "") + committed + interim); };
    r.onend = () => { setListening(false); rec.current = null; };
    r.onerror = (e: any) => { const bad = ["aborted", "not-allowed", "service-not-allowed", "audio-capture", "language-not-supported"].includes(e.error); document.querySelector<HTMLTextAreaElement>(".pane.focus textarea[aria-label='Ask Claude']")?.focus(); flash(e.error === "no-speech" ? "Voice input: didn't hear anything" : bad ? "This window's speech engine isn't available — press Fn twice (or Edit → Start Dictation) to dictate with macOS in the box" : "Voice input: " + e.error); setListening(false); };
    try { r.start(); rec.current = r; setListening(true); } catch { flash("Voice input could not start"); }
  };
  const chordX = useRef(0); const [taskOpen, setTaskOpen] = useState<string | null>(null);
  const [vim, setVim] = useState<"insert" | "normal">("insert"); const vimPending = useRef("");
  const [statusLine, setStatusLine] = useState("");
  useEffect(() => { // the user's own Claude Code status line (settings.json "statusLine"), refreshed after each turn
    if (!s || s.status === "working") return; let dead = false;
    (async () => { try { const h = await api.homeDir(); const cfg = JSON.parse(await api.readFile(h + "/.claude/settings.json")); const cmd = cfg.statusLine?.command; if (!cmd) { if (!dead) setStatusLine(""); return; }
      const j = JSON.stringify({ session_id: s.cliId, model: { id: s.model, display_name: s.model }, workspace: { current_dir: cwdOf(p, s), project_dir: p.root }, cost: { total_cost_usd: s.cost }, version: s.info?.version });
      const out = await api.shellExec(cwdOf(p, s), `printf '%s' '${j.replace(/'/g, "'\\''")}' | ${cmd}`); if (!dead) setStatusLine(out.split("\n")[0].replace(/\x1b\[[0-9;]*m/g, "").slice(0, 200)); } catch { if (!dead) setStatusLine(""); } })();
    return () => { dead = true; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s?.status, s?.turns, s?.id]);
  const agents = s ? collectAgents(s.msgs) : [];
  const agentOpen = agents.find((x) => x.id === agentId);
  useLayoutEffect(() => { // the box grows with what you type (like the CLI), up to a sensible height, then scrolls
    const ta = taRef.current; if (!ta) return; ta.style.height = "auto";
    const max = Math.max(120, Math.min(300, Math.round(window.innerHeight * 0.4)));
    ta.style.height = Math.min(ta.scrollHeight + 2, max) + "px"; ta.style.overflowY = ta.scrollHeight + 2 > max ? "auto" : "hidden";
  }, [text, s?.id, screen, picker]);
  const streamRef = useRef<HTMLDivElement>(null);
  // ⌘F in the chat: search everything in this session (cards are expanded while searching) and highlight every match like a file search
  useEffect(() => { const h = () => { if (!focused && multi) return; setFind((f) => f ?? ""); requestAnimationFrame(() => { findInput.current?.focus(); findInput.current?.select(); }); }; window.addEventListener("tern:chat-find", h); return () => window.removeEventListener("tern:chat-find", h); }, [focused, multi]);
  const paintHits = (cur: number) => {
    const H = (globalThis as unknown as { Highlight?: new (...r: Range[]) => unknown }).Highlight; const reg = (CSS as unknown as { highlights?: Map<string, unknown> }).highlights;
    if (!H || !reg) return; const rs = hitRanges.current;
    reg.set("chatfind", new H(...rs)); if (rs[cur]) reg.set("chatfind-cur", new H(rs[cur])); else reg.delete("chatfind-cur");
  };
  const showHit = (i: number) => { const r = hitRanges.current[i]; const el = streamRef.current; if (!r || !el) return; const b = r.getBoundingClientRect(), c = el.getBoundingClientRect(); if (b.top < c.top + 30 || b.bottom > c.bottom - 30) el.scrollTo({ top: el.scrollTop + b.top - c.top - c.height / 3, behavior: "smooth" }); };
  const stepHit = (d: number) => setHits((h) => { if (!h.n) return h; const cur = (h.cur + d + h.n) % h.n; paintHits(cur); showHit(cur); return { ...h, cur }; });
  useEffect(() => {
    const reg = (CSS as unknown as { highlights?: Map<string, unknown> }).highlights;
    const clear = () => { reg?.delete("chatfind"); reg?.delete("chatfind-cur"); hitRanges.current = []; };
    if (!find || !streamRef.current) { clear(); setHits({ n: 0, cur: 0 }); return clear; }
    const t = setTimeout(() => {
      const root = streamRef.current; if (!root) return; const q = find.toLowerCase(); const rs: Range[] = [];
      const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT); let n: Node | null;
      while ((n = w.nextNode()) && rs.length < 2000) { const txt = (n.nodeValue ?? "").toLowerCase(); let i = txt.indexOf(q); while (i >= 0) { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + q.length); rs.push(r); i = txt.indexOf(q, i + q.length); } }
      hitRanges.current = rs; const cur = Math.max(0, rs.length - 1); // start at the most recent match, like reading the latest
      setHits({ n: rs.length, cur }); paintHits(cur); showHit(cur);
    }, 120);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [find, findOnly, s?.msgs.length, s?.id]);
  /** Dragging from any empty spot (the margins beside the centred messages, gaps between them, beside cards) selects
   *  from the nearest line of text, like an editor, instead of from the top of the chat (WebKit's answer for empty space).
   *  A press on actual text keeps the normal behaviour. Dragging above or below the chat scrolls it. */
  const marginDrag = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || e.detail > 1 || e.shiftKey) return; const el = streamRef.current; if (!el) return; const t = e.target as HTMLElement;
    if (t.closest("button, a, input, textarea, select, summary, label, [role=button], [role=tab], [role=option], .trow2, .composer, .fbar, .screen, .agentview, .cm-editor, iframe, svg, img")) return;
    const r = el.getBoundingClientRect(); if (e.clientY < r.top || e.clientY > r.bottom || e.clientX < r.left || e.clientX > r.right - 12) return; // not over the chat, or on its scrollbar
    if (onText(el, e.clientX, e.clientY)) return; // on text: let the browser do it
    const a = caretNear(el, e.clientX, e.clientY); if (!a) return;
    e.preventDefault(); const sel = window.getSelection(); if (!sel) return; sel.removeAllRanges(); sel.collapse(a.node, a.offset);
    let mx = e.clientX, my = e.clientY, raf = 0;
    const extend = () => { const rr = el.getBoundingClientRect(); const b = caretNear(el, mx, Math.min(rr.bottom - 2, Math.max(rr.top + 2, my))); if (b) sel.setBaseAndExtent(a.node, a.offset, b.node, b.offset); };
    const tick = () => { const rr = el.getBoundingClientRect(); const over = my < rr.top ? my - rr.top : my > rr.bottom ? my - rr.bottom : 0;
      if (over) { el.scrollTop += Math.max(-40, Math.min(40, over / 2)); extend(); raf = requestAnimationFrame(tick); } else raf = 0; };
    const move = (m: MouseEvent) => { mx = m.clientX; my = m.clientY; extend(); if (!raf) raf = requestAnimationFrame(tick); };
    const up = () => { cancelAnimationFrame(raf); window.removeEventListener("mousemove", move); window.removeEventListener("mouseup", up, true); };
    window.addEventListener("mousemove", move); window.addEventListener("mouseup", up, true);
  };

  const jump = (d: -1 | 1) => { const el = streamRef.current; if (!el) return; const us = Array.from(el.querySelectorAll<HTMLElement>(".user")); const top = el.scrollTop; const tgt = d < 0 ? [...us].reverse().find((u) => u.offsetTop < top - 4) : us.find((u) => u.offsetTop > top + 4); if (!tgt && d < 0 && from > 0) { showOlder(); return; } if (tgt) el.scrollTo({ top: tgt.offsetTop - 6, behavior: "smooth" }); else el.scrollTo({ top: d < 0 ? 0 : el.scrollHeight, behavior: "smooth" }); };
  const [imgs, setImgs] = useState<string[]>([]);
  const ghost = !!(s?.suggestion && s.status !== "working" && !text && !screen && !picker && !imgs.length);
  const [files, setFiles] = useState<string[]>([]);
  const lastLen = (() => { const m = s?.msgs[s.msgs.length - 1]; return m?.kind === "text" || m?.kind === "thinking" ? m.text.length : 0; })();
  // Follow new output only while you are at the bottom. Scrolling up stops it; scrolling back to the end (or sending) turns it on again.
  const stick = useRef(true); const [away, setAway] = useState(false);
  const toEnd = () => { const el = streamRef.current; if (el) el.scrollTop = el.scrollHeight; };
  // Only the latest messages are drawn (a long chat drawn whole kept ~1 MB per message in WebKit); older ones are added as
  // you scroll up, keeping your place. Search draws everything while it is open, so it finds every message.
  const WINDOW = 60;
  const [shown, setShown] = useState(WINDOW);
  useEffect(() => { setShown(WINDOW); }, [s?.id]);
  const total = s?.msgs.length ?? 0;
  const from = find !== null ? 0 : Math.max(0, total - shown);
  const keepPos = useRef<number | null>(null); const olderRef = useRef<HTMLButtonElement>(null);
  const showOlder = () => { const el = streamRef.current; if (el) keepPos.current = el.scrollHeight - el.scrollTop; setShown((n) => n + WINDOW); };
  useLayoutEffect(() => { const el = streamRef.current; if (el && keepPos.current != null) { el.scrollTop = el.scrollHeight - keepPos.current; keepPos.current = null; } }, [shown]);
  useEffect(() => { // near the top: add the next older ones
    const b = olderRef.current, el = streamRef.current; if (!b || !el) return;
    const io = new IntersectionObserver((es) => { if (es[0].isIntersecting) showOlder(); }, { root: el, rootMargin: "400px 0px 0px 0px" });
    io.observe(b); return () => io.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [from, s?.id]);
  const onStreamScroll = () => { const el = streamRef.current; if (!el) return; const atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 48; stick.current = atEnd; setAway(!atEnd); };
  useEffect(() => { stick.current = true; setAway(false); requestAnimationFrame(toEnd); }, [s?.id]);
  useEffect(() => { if (stick.current) toEnd(); }, [s?.msgs.length, s?.status, lastLen]);
  useEffect(() => { // text typed out frame by frame, cards opening, images loading: keep following while stuck to the end
    const el = streamRef.current; if (!el) return;
    const mo = new MutationObserver(() => { if (stick.current) toEnd(); });
    mo.observe(el, { childList: true, subtree: true, characterData: true });
    return () => mo.disconnect();
  }, [s?.id]);
  const changed = Object.keys(p.git).length;
  const MODES = ["manual", "acceptEdits", "auto", "plan", "bypassPermissions"];
  const MODE_LABEL: Record<string, string> = { manual: "Ask every time", default: "Ask every time", acceptEdits: "Auto-edit", auto: "Auto (Claude decides)", plan: "Plan", bypassPermissions: "Skip permissions" };
  const modeLabel = MODE_LABEL[s?.mode ?? "acceptEdits"] + (s?.pendingMode ? ` → ${MODE_LABEL[s.pendingMode]} after this turn` : "");
  const toggleMode = () => {
    if (!s) return;
    const cur = s.pendingMode ?? s.mode;
    const next = MODES[(MODES.indexOf(cur === "default" ? "manual" : cur) + 1) % MODES.length];
    if (next === "bypassPermissions" && !confirm("Skip permissions starts Claude with --dangerously-skip-permissions: it runs any command and edits any file without asking. Continue?")) return;
    setSessionMode(next, s.id);
  };
  const [cmds, setCmds] = useState<Slash[]>([]);
  const [hist, setHist] = useState<Hist[] | null>(null);
  const [sel, setSel] = useState(0);
  const [dismissed, setDismissed] = useState(false);
  useEffect(() => { api.claudeSlash(p.root).then(setCmds).catch(() => setCmds([])); }, [p.root]);
  const q = /^\/(\S*)$/.exec(text)?.[1]?.toLowerCase();
  const fromClaude: Slash[] = (s?.info?.slash ?? []).filter((n) => !BUILTIN.some((b) => b.name === n) && !cmds.some((c) => c.name === n)).map((n) => ({ name: n, desc: "Claude Code command", source: "claude" }));
  const all = [...BUILTIN, ...cmds.filter((c) => !BUILTIN.some((b) => b.name === c.name)), ...fromClaude];
  const items = q === undefined || dismissed ? [] : [...all.filter((c) => c.name.toLowerCase().startsWith(q)), ...all.filter((c) => !c.name.toLowerCase().startsWith(q) && c.name.toLowerCase().includes(q))].slice(0, 12);
  const at = /(?:^|\s)@([^\s@]*)$/.exec(text)?.[1];
  useEffect(() => { if (at !== undefined && !files.length) api.searchFiles(cwdOf(p, s)).then((f) => setFiles(f.map((x) => x.startsWith(cwdOf(p, s) + "/") ? x.slice(cwdOf(p, s).length + 1) : x))).catch(() => {}); /* eslint-disable-next-line */ }, [at !== undefined]);
  const fitems = at === undefined || dismissed ? [] : files.filter((f) => f.toLowerCase().includes(at.toLowerCase())).sort((a, b) => (a.toLowerCase().indexOf(at.toLowerCase()) - b.toLowerCase().indexOf(at.toLowerCase())) || a.length - b.length).slice(0, 8);
  const pickFile = (f: string) => setText(text.replace(/@([^\s@]*)$/, "@" + f + " "));
  useEffect(() => { setSel(0); setDismissed(false); }, [q, at]);
  const onPaste = (e: React.ClipboardEvent) => {
    const all = Array.from(e.clipboardData.files); if (!all.length) return;
    e.preventDefault();
    all.forEach((f) => {
      const r = new FileReader();
      if (f.type.startsWith("image/")) { r.onload = () => setImgs((x) => [...x, String(r.result)]); r.readAsDataURL(f); }
      else if (f.size <= 400_000) { r.onload = () => { const t = String(r.result); if (t.includes("\u0000")) return flash(`${f.name} is a binary file — drop it from Finder to attach by path`); { const cur = useStore.getState().drafts[draftKey] ?? ""; setText(cur + (cur && !cur.endsWith("\n") ? "\n" : "") + `File ${f.name}:\n\`\`\`\n${t}\n\`\`\`\n`); } }; r.readAsText(f); }
      else flash(`${f.name} is too large to paste (400 KB max) — mention it with @ instead`);
    });
  };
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
    if (name === "model" && rest && s) { setText(""); setModel(s.id, rest.trim()); flash("Model: " + rest.trim()); return; }
    if (name === "vim") { setText(""); useStore.getState().setSettings({ vimInput: !settings.vimInput }); flash(settings.vimInput ? "Vim keys off" : "Vim keys on — Esc for normal mode"); return; }
    if (name === "color") { setText(""); if (s) { const C = ["#e08a63", "#7aa2ff", "#8fd19e", "#b794f6", "#f2b66d", "#f08aa0"]; const i = C.indexOf(s.color ?? ""); setColor(s.id, rest || C[(i + 1) % C.length]); } return; }
    if (name === "focus") { setText(""); setFocusMode(!focusMode); flash(focusMode ? "Showing everything" : "Focus: only answers"); return; }
    if (name === "terminal" || name === "cli") { setText(""); if (s) useStore.getState().continueInTerminal(s.id); return; }
    if (name === "reload-plugins" || name === "restart") { setText(""); if (s) doRestart(); return; }
    if (name === "bug") { setText(""); api.openUrl("https://github.com/anthropics/claude-code/issues/new"); return; }
    if (name === "rename") { setText(""); const t = rest || prompt("Rename session", s?.title ?? ""); if (t && s) renameSession(s.id, t); return; }
    if (name === "effort") { setText(""); if (s) { if (["low", "medium", "high", "xhigh", "max"].includes(rest)) setEffort(s.id, rest); else setPicker("effort"); } return; }
    if (name === "model") { setText(""); if (!s) newSession(); setPicker("model"); return; }
    if (name === "copy" || name === "export") {
      setText(""); if (!s) return;
      const md = s.msgs.map((m) => m.kind === "user" ? `## You\n\n${m.text}\n` : m.kind === "text" ? `${m.text}\n` : m.kind === "tool" ? `> ${m.name} ${m.summary}\n` : "").filter(Boolean).join("\n");
      if (name === "copy") copyText(md).then(() => flash("Conversation copied")); else { const f = `${cwdOf(p, s)}/claude-${s.title.replace(/[^\w]+/g, "-").slice(0, 30)}.md`; api.writeFile(f, md).then(() => { flash("Saved " + f.split("/").pop()); useStore.getState().openFile(f); }).catch((e) => flash(String(e).slice(0, 100))); }
      return;
    }
    if (name === "diff") { setText(""); setCenter("review"); return; }
    if (name === "expand") { setText(""); setExpandAll(!expandAll); return; }
    if (name === "clear" || name === "new") { setText(""); newSession(); return; }
    if (s?.engine === "cli" && CLI_OWN_SCREENS.has(SCREEN_CMDS[name] ?? "")) { setText(""); send(`/${name}${rest ? " " + rest : ""}`); return; } // the CLI shows its own (the engine opens its screen)
    if (SCREEN_CMDS[name] && !cmds.some((c) => c.name === name && c.source !== "built-in")) { setText(""); if (!s) newSession(); setScreen(SCREEN_CMDS[name]); return; }
    if (TERMINAL_ONLY.has(name) && !cmds.some((c) => c.name === name)) { flash(`/${name} is an interactive Claude Code command — run it in the terminal`); return; }
    send(`/${name}${rest ? " " + rest : ""}`); setText("");
  };
  const doRestart = () => { if (!s) return; if (s.status === "working" && !confirm("Claude is still working. Restart anyway? The current turn stops.")) return; restartSession(s.id); };
  // When Claude finishes by asking you something, offer the likely answer as grey text in the box (→ to use it), like the CLI.
  // The option Claude marks as recommended needs no model call; otherwise Claude is asked briefly on the side.
  useEffect(() => {
    if (!s || s.status !== "done" || !settings.suggestPrompts || s.engine === "cli") return; const sid = s.id, turn = s.turns;
    const t = setTimeout(async () => {
      const cur = useStore.getState().projects.flatMap((x) => x.sessions).find((x) => x.id === sid);
      if (!cur || cur.suggestion || cur.turns !== turn || cur.status !== "done") return;
      const last = [...cur.msgs].reverse().find((m) => m.kind === "text") as { text: string } | undefined;
      if (!last || !endsWithQuestion(last.text)) return;
      let sug = recommendedOption(last.text);
      if (!sug) { try { const r = await ctl(sid, "side_question", { question: SUGGEST_PROMPT }, 45000); sug = String(r?.response ?? "").trim().replace(/^["“']|["”']$/g, "").split("\n")[0].slice(0, 160); } catch { return; } }
      const now = useStore.getState().projects.flatMap((x) => x.sessions).find((x) => x.id === sid);
      if (sug && now && now.turns === turn && !now.suggestion && now.status === "done") useStore.getState().setSuggestion(sid, sug);
    }, 1500);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [s?.status, s?.turns, s?.id, settings.suggestPrompts]);
  const [improving, setImproving] = useState(false); const [undoText, setUndoText] = useState<string | null>(null);
  /** ✨ Improve: Claude rewrites the draft into a clear, correct engineering prompt (using what it knows about this session), puts it back in the box; you review and press Enter. */
  const improve = async () => {
    const t = text.trim(); if (!t || improving) return;
    const sid = s?.id ?? newSession(); setImproving(true);
    try {
      const r = await ctl(sid, "side_question", { question: IMPROVE_PROMPT + t }, 90000); // a CLI session asks its Stream helper
      let out = String(r?.response ?? "").trim().replace(/^```[a-z]*\n?|```$/g, "").replace(/^(improved|rewritten) prompt:\s*/i, "").trim();
      if (/^["“].*["”]$/s.test(out)) out = out.slice(1, -1).trim();
      if (!out) throw new Error("empty answer");
      setUndoText(text); setText(out);
      requestAnimationFrame(() => { const ta = taRef.current; if (ta) { ta.focus(); ta.setSelectionRange(out.length, out.length); } });
    } catch (e) { flash("Could not improve the prompt: " + String((e as Error).message ?? e).slice(0, 80)); }
    finally { setImproving(false); }
  };
  const submit = () => {
    const t = text.trim(); if (!t && !imgs.length) return; setUndoText(null); stick.current = true; setAway(false); requestAnimationFrame(toEnd);
    if (t.startsWith("!") && t.length > 1 && s) { const cmd = t.slice(1).trim(); setText(""); useStore.getState().runShellInChat(s.id, cmd); return; }
    histIdx.current = -1;
    if (t.startsWith("/") && !imgs.length) { const [w, ...r] = t.slice(1).split(/\s+/); return run(w, r.join(" ")); }
    send(text); setText("");
  };
  const pick = (c: Slash) => { if (["resume", "clear", "new", "compact", "vim", "color", "focus", "reload-plugins", "bug", "restart", "terminal", "rename", "effort", "copy", "export", "diff", "expand", "model"].includes(c.name) || SCREEN_CMDS[c.name]) run(c.name); else setText(`/${c.name} `); };
  /** A small vim for the message box: Esc → normal; h j k l w b 0 $ x dd i a A I o. Returns true when it handled the key. */
  const vimKey = (e: React.KeyboardEvent<HTMLTextAreaElement>): boolean => {
    const ta = e.currentTarget;
    if (vim === "insert") { if (e.key === "Escape" && !items.length && !fitems.length) { e.preventDefault(); setVim("normal"); vimPending.current = ""; return true; } return false; }
    if (e.metaKey || e.ctrlKey || e.altKey) return false;
    if (e.key === "Enter") { return false; }
    e.preventDefault();
    const v = ta.value; const pos = ta.selectionStart; const set = (n: number) => ta.setSelectionRange(n, n);
    const ls = v.lastIndexOf("\n", pos - 1) + 1; const le = (() => { const i = v.indexOf("\n", pos); return i < 0 ? v.length : i; })();
    const k = e.key;
    if (vimPending.current === "d") { vimPending.current = ""; if (k === "d") { const a = ls, b = Math.min(v.length, le + 1); setText(v.slice(0, a) + v.slice(b)); requestAnimationFrame(() => set(a)); } return true; }
    switch (k) {
      case "i": setVim("insert"); break;
      case "a": setVim("insert"); set(Math.min(v.length, pos + 1)); break;
      case "A": setVim("insert"); set(le); break;
      case "I": setVim("insert"); set(ls); break;
      case "o": { setText(v.slice(0, le) + "\n" + v.slice(le)); setVim("insert"); requestAnimationFrame(() => set(le + 1)); break; }
      case "h": set(Math.max(ls, pos - 1)); break;
      case "l": set(Math.min(le, pos + 1)); break;
      case "j": { const n = le + 1; if (n <= v.length) { const e2 = v.indexOf("\n", n); set(Math.min(n + (pos - ls), e2 < 0 ? v.length : e2)); } break; }
      case "k": { if (ls > 0) { const ps = v.lastIndexOf("\n", ls - 2) + 1; set(Math.min(ps + (pos - ls), ls - 1)); } break; }
      case "0": set(ls); break;
      case "$": set(le); break;
      case "w": { const m = /\s+\S|$/.exec(v.slice(pos + 1)); set(m ? pos + 1 + m[0].length - (m[0].trim() ? 1 : 0) : v.length); break; }
      case "b": { const before = v.slice(0, pos).replace(/\s+$/, ""); set(Math.max(0, before.search(/\S+$/))); break; }
      case "x": setText(v.slice(0, pos) + v.slice(pos + 1)); requestAnimationFrame(() => set(pos)); break;
      case "d": vimPending.current = "d"; break;
      case "Escape": break;
    }
    return true;
  };
  const lastBefore = (i: number, kind: "text" | "user") => { for (let k = i - 1; k >= 0; k--) { const m = s!.msgs[k]; if (m.kind === kind) return m.text; } return ""; };
  const renderMsg = (m: Msg, i: number) => {
    if (!s) return null;
    const live = s.status === "working" || s.status === "waiting";
    if (find && findOnly) { const hay = JSON.stringify(m.kind === "tool" ? { n: m.name, s: m.summary, r: m.result, k: m.kids } : m).toLowerCase(); if (!hay.includes(find.toLowerCase()) || m.kind === "turn" || m.kind === "checkpoint") return null; }
    if (focusMode && (m.kind === "tool" || m.kind === "thinking" || m.kind === "checkpoint")) return null;
    switch (m.kind) {
      case "user": return <div key={i} className="user"><button className="uedit" aria-label="Edit and resend" title="Put this message back in the box to change it" onClick={() => { setText(m.text); setFind(null); }}>Edit</button><button className="uedit urew" aria-label="Rewind to here" title="Go back to just before this message (conversation, optionally files)" onClick={() => setScreen("rewind")}>Rewind</button>{m.images?.map((u, k) => <img key={k} className="uimg" src={u} alt="attached" />)}{m.text}</div>;
      case "text": return <Rich key={i} text={m.text} streaming={m.streaming} />;
      case "thinking": return settings.showThinking || !m.streaming ? <Thinking key={i} m={m} live={live && settings.showThinking} /> : null;
      case "tool": // a question or plan already has its own card: the raw tool call would only repeat it
        if ((m.name === "AskUserQuestion" || m.name === "ExitPlanMode") && s.msgs.some((x) => (x.kind === "ask" || x.kind === "plan") && x.toolUseId === m.id)) return null;
        return <ToolCard key={m.id || i} m={m} live={live} showThinking={settings.showThinking} />;
      case "perm": return <PermCard key={m.id} m={m} onAnswer={(d) => answerCard(s.id, m.id, { decision: d })} />;
      case "ask": return <AskCard key={m.id} m={m} onAnswer={(answers) => answerCard(s.id, m.id, { answers })} />;
      case "plan": return <PlanCard key={m.id} m={m} onAnswer={(d, note) => answerCard(s.id, m.id, { decision: d, note })} />;
      case "turn": return <TurnFooter key={i} m={m} onCopy={() => copyText(lastBefore(i, "text")).then(() => flash("Copied"))} onRetry={() => send(lastBefore(i, "user"))} onFork={() => forkSession(s.id)} />;
      case "notice": return <div key={i} className="notice">{m.text}</div>;
      case "checkpoint": return <Checkpoint key={i} m={m} onFiles={() => setDiff({ title: "This turn", a: m.before, b: m.after, files: m.files })} onRestore={() => restoreCheckpoint(s.id, i)} />;
      case "error": return <div key={i} className="err">{m.text}</div>;
    }
  };
  return (
    <SidCtx.Provider value={s?.id ?? ""}><OpenAgent.Provider value={setAgentId}><ExpandAll.Provider value={expandAll || !!find}>
    <div className={"pane" + (focused ? " focus" : "") + (multi ? " multi" : "")} data-pane={index} onMouseDown={marginDrag} onMouseDownCapture={() => { if (s && !focused) setSession(s.id); }}
      onKeyDownCapture={(e) => { if (e.ctrlKey && !e.metaKey && !e.altKey && e.key.toLowerCase() === "c" && (s?.status === "working" || s?.status === "waiting")) { e.preventDefault(); e.stopPropagation(); stop(); } }}>
      {s?.engine === "cli" && s.cliTerm && <CliDrawer sid={s.id} why={s.cliTerm === "auto" ? s.cliWhy ?? "" : null} onClose={() => { useStore.getState().showCliTerm(s.id, false); setTimeout(() => taRef.current?.focus(), 0); }} />}
      {multi || s?.wt ? <PaneHeader s={s} index={index} multi={multi} onReview={() => s?.wt && setDiff({ title: `${s.wt.branch} → ${s.wt.base}`, a: s.wt.baseSha, files: [] })} /> : null}
      {agentOpen && s && <AgentView m={agentOpen} all={agents} onOpen={setAgentId} onClose={() => setAgentId(null)} live={s.status === "working"} />}
      {taskOpen && s && <TaskView sid={s.id} task={s.tasks?.find((t) => t.id === taskOpen)} id={taskOpen} onClose={() => setTaskOpen(null)} />}
      {screen && s && <ClaudeScreen screen={screen} p={p} s={s} onClose={() => setScreen(null)} onOpenAgent={setAgentId} />}
      {picker && s && (picker === "model" ? <ModelChoice s={s} onClose={() => setPicker(null)} /> : <EffortChoice s={s} onClose={() => setPicker(null)} />)}
      {hist && <ResumePicker hist={hist} onPick={loadHist} onClose={() => setHist(null)} />}
      {diff && s && <AgentDiff cwd={cwdOf(p, s)} {...diff} onClose={() => setDiff(null)} wt={s.wt ? { base: s.wt.base, branch: s.wt.branch, merged: !!s.wt.merged, merge: () => wtMerge(s.id), discard: () => { setDiff(null); wtDiscard(s.id); } } : undefined} />}
      {find !== null && <div className="fbar" role="search" onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); setFind(null); taRef.current?.focus(); } }}>
        <Icon n="search" s={13} c="var(--fa)" />
        <input ref={findInput} autoFocus aria-label="Search this conversation" placeholder="Search the whole conversation (thoughts, tool calls, results)…" value={find} onChange={(e) => setFind(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); setFind(null); } else if (e.key === "Enter") { e.preventDefault(); stepHit(e.shiftKey ? -1 : 1); } }} />
        <span className="fcount" aria-label="Matches">{find ? (hits.n ? `${hits.cur + 1} / ${hits.n}` : "No results") : ""}</span>
        <button className="iconbtn" aria-label="Previous match" title="Previous (⇧⏎)" disabled={!hits.n} onClick={() => stepHit(-1)}>↑</button>
        <button className="iconbtn" aria-label="Next match" title="Next (⏎)" disabled={!hits.n} onClick={() => stepHit(1)}>↓</button>
        <button className={"chip" + (findOnly ? " on" : "")} aria-pressed={findOnly} title="Show only the messages that match" onClick={() => setFindOnly(!findOnly)}>Only matches</button>
        <button className="iconbtn" aria-label="Close search" onClick={() => setFind(null)}>✕</button></div>}
      <div className="jump" aria-label="Jump between messages"><button aria-label="Previous message" onClick={() => jump(-1)}>↑</button><button aria-label="Next message" onClick={() => jump(1)}>↓</button></div>
      <div ref={streamRef} className="stream" onScroll={onStreamScroll} onMouseUp={(e) => {
        if (!settings.copyOnSelect) return;
        const el = e.currentTarget;
        setTimeout(() => { const t = selectedText(el); if (t) copyText(t).then((ok) => ok && flash("Copied")); }, 0);
      }}>
        {!s && <div className="empty"><div><div className="emark"><ClaudeMark s={44} /></div><div className="big">Claude</div><div>Start a session. Each session is its own Claude Code process in <b>{p.name}</b>.</div><button className="primary" onClick={() => newSession()}>New session</button></div></div>}
        {from > 0 && <button ref={olderRef} className="older" aria-label="Show earlier messages" onClick={showOlder}>Show {Math.min(WINDOW, from)} earlier messages · {from} not shown</button>}
        {s?.msgs.slice(from).map((m, k) => renderMsg(m, from + k))}
        {s && (s.status === "working" || s.status === "waiting") && <ActivityLine s={s} />}
        {s && s.status !== "working" && s.status !== "waiting" && (() => { const n = collectAgents(s.msgs).filter((a) => a.agent?.background && a.agent.status === "running").length;
          return n > 0 ? <div className="thinking act bgwork" role="status" aria-label="Background agents"><span className="spin" />{n} agent{n > 1 ? "s are" : " is"} still working in the background · Claude continues when {n > 1 ? "they report" : "it reports"} back</div> : null; })()}
        <div ref={end} />
        {away && s && <button className="tolatest" aria-label="Jump to latest" title="Back to the latest message (follows new output again)" onClick={() => { stick.current = true; setAway(false); toEnd(); }}>↓ Latest</button>}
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
        {s?.tasks && s.tasks.length > 0 && <div className="agentstrip" role="group" aria-label="Background tasks">{s.tasks.map((t) => <button key={t.id} className="achip" onClick={() => setTaskOpen(t.id)} title="Open this background task"><span className="adot running" />{t.description || t.kind}</button>)}</div>}
        {agents.length > 0 && <div className="agentstrip" role="group" aria-label="Sub-agents">{agents.filter((x) => x.agent!.status === "running" || showDone).map((x) => <button key={x.id} className="achip" onClick={() => setAgentId(x.id)} title="Open this sub-agent"><span className={"adot " + x.agent!.status} />{x.agent!.description || x.agent!.type}<small>{fmtK(x.agent!.tokens)}</small></button>)}
          {agents.some((x) => x.agent!.status !== "running") && <button className="achip dim" aria-label="Finished sub-agents" aria-pressed={showDone} onClick={() => setShowDone(!showDone)} title="Finished sub-agents stay in the conversation; show them here too">{showDone ? "Hide" : "Show"} {agents.filter((x) => x.agent!.status !== "running").length} finished</button>}</div>}
        {s && s.todos && s.todos.length > 0 && <TodoPanel todos={s.todos} />}
        {s?.queue && s.queue.length > 0 && <div className="queue" aria-label="Queued messages">{s.queue.map((q, i) => <span key={i} className="qchip" title="Sent when Claude finishes">{q.slice(0, 40)}<button aria-label="Remove queued message" onClick={() => unqueue(s.id, i)}>✕</button></span>)}</div>}
        {!hist && fitems.length > 0 && <div className="slashmenu filemenu" role="listbox" aria-label="Files">
          <div className="smlist">{fitems.map((f, i) => <button key={f} role="option" aria-selected={i === sel} className={"smi" + (i === sel ? " on" : "")} onMouseMove={() => setSel(i)} onMouseDown={(e) => e.preventDefault()} onClick={() => pickFile(f)}><span className="sicon">@</span><span className="stext"><span className="sname">{f.split("/").pop()}</span><span className="sdesc">{f}</span></span></button>)}</div>
        </div>}
        {changed > 0 && changed !== hideChanged && (!multi || focused) && <div className="changes"><Icon n="diff" c="var(--clay)" /><span>{changed} file{changed > 1 ? "s" : ""} changed</span><span className="spacer" /><button className="primary" onClick={() => setCenter("review")}>Review</button><button className="iconbtn" aria-label="Hide changes bar" title="Hide (it comes back if more files change)" onClick={() => setHideChanged(changed)}>✕</button></div>}
        {statusLine && <div className="statusline" aria-label="Status line">{statusLine}</div>}
        {s?.engine === "cli" && s.cliWait && !s.cliTerm && <div className="card cliwait" role="status" aria-label="Waiting in the CLI"><Icon n="term" s={14} /><span><b>Claude is waiting for an answer in the CLI.</b> {s.cliWait}</span><span className="spacer" /><button className="primary" onClick={() => useStore.getState().showCliTerm(s.id, true)}>Answer in CLI</button></div>}
        <div className="composer">
          {imgs.length > 0 && <div className="imgs">{imgs.map((u, i) => <span key={i} className="imgchip"><img src={u} alt="pasted" /><button aria-label="Remove image" onClick={() => setImgs(imgs.filter((_, j) => j !== i))}>✕</button></span>)}</div>}
          <div className="tawrap">{ghost && <div className="sugghost" aria-label="Suggested prompt" title="→ or Tab to use it, or just type something else">{s!.suggestion}<kbd>→</kbd></div>}
          <textarea ref={taRef} onFocus={() => { if (s && s.status !== "working") warmSession(s.id); }} aria-label="Ask Claude" placeholder={ghost ? "" : settings.vimInput && vim === "normal" ? "-- NORMAL --  (i to type)" : "Ask Claude…"} value={text} onChange={(e) => { if (s?.suggestion) dismissSuggestion(s.id); setText(e.target.value); }} onPaste={onPaste}
            onKeyDown={(e) => {
              if (settings.vimInput && vimKey(e)) return;
              if (e.metaKey && e.shiftKey && (e.key === "i" || e.key === "I")) { e.preventDefault(); improve(); return; }
              // Option+Enter adds a new line, like Shift+Enter (the CLI's shortcut, for those used to it)
              if (e.key === "Enter" && e.altKey && !e.metaKey && !e.ctrlKey && !e.nativeEvent.isComposing) {
                e.preventDefault(); document.execCommand("insertText", false, "\n"); return; } // like typing it: caret and undo stay right
              if (ghost && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey && (e.key === "ArrowRight" || e.key === "Tab")) { // accept the suggestion like the CLI
                e.preventDefault(); const t = s!.suggestion!; setText(t); dismissSuggestion(s!.id); requestAnimationFrame(() => taRef.current?.setSelectionRange(t.length, t.length)); return; }
              if (fitems.length) {
                if (e.key === "ArrowDown") { e.preventDefault(); setSel((sel + 1) % fitems.length); return; }
                if (e.key === "ArrowUp") { e.preventDefault(); setSel((sel - 1 + fitems.length) % fitems.length); return; }
                if (e.key === "Escape") { e.preventDefault(); setDismissed(true); return; }
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) { e.preventDefault(); pickFile(fitems[sel]); return; }
              }
              if (e.key === "Escape" && (s?.status === "working" || s?.status === "waiting")) { e.preventDefault(); stop(); return; }
              if (e.key === "Tab" && e.shiftKey) { e.preventDefault(); toggleMode(); return; }
              if (e.ctrlKey && e.key.toLowerCase() === "b" && s) { e.preventDefault(); const walk = (l: Msg[]): Extract<Msg, { kind: "tool" }> | undefined => { for (let i = l.length - 1; i >= 0; i--) { const m = l[i]; if (m.kind === "tool") { const k = m.kids && walk(m.kids); if (k) return k; if (m.state === "run" && m.name === "Bash") return m; } } return undefined; }; const t = walk(s.msgs); if (t) void backgroundTool(s.id, t.id); else flash("No command is running"); return; }
              if (e.ctrlKey && e.key.toLowerCase() === "x") { e.preventDefault(); chordX.current = Date.now(); return; }
              if (e.ctrlKey && e.key.toLowerCase() === "s" && Date.now() - chordX.current < 1500) { e.preventDefault(); chordX.current = 0; const t = text.trim(); if (t && s) { setText(""); void sendNow(s.id, t); } return; }
              if (e.ctrlKey && e.key.toLowerCase() === "o") { e.preventDefault(); setExpandAll(!expandAll); return; }
              if (!screen && !agentId && !taskOpen && !items.length && !fitems.length && !e.shiftKey && !e.altKey && !e.metaKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) {
                const ta = e.currentTarget; const h = sentHistory();
                const atTop = ta.selectionStart === 0 && ta.selectionEnd === 0, atEnd = !ta.value.slice(ta.selectionEnd).includes("\n");
                if (e.key === "ArrowUp" && h.length && (atTop || (histIdx.current >= 0 && !ta.value.slice(0, ta.selectionStart).includes("\n")))) { e.preventDefault(); if (histIdx.current < 0) histDraft.current = text; histIdx.current = Math.min(h.length - 1, histIdx.current + 1); setText(h[h.length - 1 - histIdx.current]); requestAnimationFrame(() => ta.setSelectionRange(0, 0)); return; }
                if (e.key === "ArrowDown" && histIdx.current >= 0 && atEnd) { e.preventDefault(); histIdx.current -= 1; setText(histIdx.current < 0 ? histDraft.current : h[h.length - 1 - histIdx.current]); return; }
              }
              if (items.length) {
                if (e.key === "ArrowDown") { e.preventDefault(); setSel((sel + 1) % items.length); return; }
                if (e.key === "ArrowUp") { e.preventDefault(); setSel((sel - 1 + items.length) % items.length); return; }
                if (e.key === "Escape") { e.preventDefault(); setDismissed(true); return; }
                if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey && items[sel].name !== q)) { e.preventDefault(); pick(items[sel]); return; }
              }
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) { e.preventDefault(); submit(); }
            }}/></div>
          <div className="crow">
            <FolderChip p={p} s={s} />
            <button className={"chip" + (listening ? " on" : "")} aria-label="Voice input" aria-pressed={listening} title="Dictate your message" onClick={toggleVoice}>🎙</button>
            {s && <button className="chip" aria-label="Restart Claude" title="Restart Claude for this session: same conversation, fresh process (reloads tools, MCP servers, plugins, settings) — /restart" onClick={doRestart}>↻</button>}
            {s?.cliId && s.engine !== "cli" && <button className="chip" aria-label="Continue in terminal" title="Continue this conversation in the interactive Claude Code CLI, in the terminal panel (/terminal). Use it for what only the interactive CLI has, such as Artifacts." onClick={() => useStore.getState().continueInTerminal(s.id)}><Icon n="term" s={13} /></button>}
            <button className={"chip" + (improving ? " on" : "")} aria-label="Improve prompt" disabled={!text.trim() || improving} title="Improve: fix grammar and turn the draft into a clear engineering prompt (⌘⇧I). Review it, then press Enter." onClick={improve}>{improving ? "Improving…" : "✨ Improve"}</button>
            {undoText !== null && !improving && <button className="chip" aria-label="Undo improve" title="Put your original text back" onClick={() => { setText(undoText); setUndoText(null); }}>↶ Original</button>}
            {s && s.msgs.length > 0 && <button className={"chip" + (expandAll ? " on" : "")} aria-label="Expand all" aria-pressed={expandAll} title="Show every thought and tool call (Ctrl+O)" onClick={() => setExpandAll(!expandAll)}>⇱</button>}
            {s && s.msgs.length > 0 && <button className="chip" aria-label="Search conversation" title="Search this conversation" onClick={() => setFind(find === null ? "" : null)}><Icon n="search" s={13} /></button>}
            <button className={"chip" + (s?.mode === "bypassPermissions" ? " mode-warn" : "")} onClick={toggleMode} title="Cycle permission mode: Ask every time → Auto-edit → Auto (Claude decides) → Plan → Skip permissions" aria-label={`Permission mode: ${modeLabel}`}><Icon n="pencil" s={13} />{modeLabel}</button>
            {s && <button className={"chip" + (s.engine === "cli" ? " on" : "")} aria-label="Engine" title={s.engine === "cli" ? "CLI engine: the real interactive claude runs behind this chat. Click for the stream engine (claude -p)." : "Stream engine (claude -p). Click to run the real interactive claude behind this chat instead (CLI engine)."} onClick={() => useStore.getState().setEngine(s.id, s.engine === "cli" ? "stream" : "cli")}>{s.engine === "cli" ? "CLI" : "Stream"}</button>}
            {s?.engine === "cli" && <button className={"chip" + (s.cliTerm ? " on" : "")} aria-label="CLI screen" aria-pressed={!!s.cliTerm} title="Show the real CLI screen behind this chat (for its own dialogs and menus)" onClick={() => useStore.getState().showCliTerm(s.id, !s.cliTerm)}><Icon n="term" s={13} /></button>}
            <span className="spacer" />
            {s && <button className="chip" aria-label="Model" title="Choose the model (/model)" onClick={() => setPicker("model")}>{(s.modelPref || s.model || "model").replace(/^claude-/, "").replace(/-\d.*$/, "")}</button>}
            {s && <button className="chip" aria-label="Effort" title="Choose how hard it thinks (/effort)" onClick={() => setPicker("effort")}>{s.effort || "effort"}</button>}
            <ContextRing used={s?.ctx} window={s?.window} onClick={() => setScreen("context")} />
            {rate?.five && <button className="chip meter" aria-label="Plan usage" title={`5-hour window, resets in ${untilReset(rate.five.resets)}`} onClick={() => setScreen("usage")}>{pct(rate.five.used)}%</button>}
            {s && s.cost > 0 && <button className="cost" aria-label="Session cost" title="Cost of this session so far (reported by Claude Code)" onClick={() => setScreen("cost")}>{fmtCost(s.cost)}</button>}
            {s?.status === "working" || s?.status === "waiting"
              ? <button className="send stopb" aria-label="Stop" onClick={() => stop()}><Icon n="stop" s={14} c="#1a0f0a" /></button>
              : <button className="send" aria-label="Send" onClick={submit}><Icon n="up" c="#1a0f0a" /></button>}
          </div>
        </div>
      </div>
    </div>
    </ExpandAll.Provider></OpenAgent.Provider></SidCtx.Provider>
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
  useEffect(() => { // files dragged in from Finder become @mentions in the focused session's box
    let un: (() => void) | undefined;
    if ((window as unknown as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__) import("@tauri-apps/api/webview").then((m) => m.getCurrentWebview().onDragDropEvent((ev) => {
      if (ev.payload.type !== "drop") return;
      const st = useStore.getState(); const pr = st.projects.find((x) => x.id === st.activeId); const se = pr?.sessions.find((x) => x.id === pr.activeSession); if (!pr || !se) return;
      const base = cwdOf(pr, se); const key = se.id + "@" + pr.id;
      const refs = ev.payload.paths.map((f) => "@" + (f.startsWith(base + "/") ? f.slice(base.length + 1) : f)).join(" ");
      const cur = st.drafts[key] ?? ""; st.setDraft(key, cur + (cur && !cur.endsWith(" ") ? " " : "") + refs + " ");
      if (!st.showClaude) useStore.setState({ showClaude: true });
    }).then((f) => { un = f; })).catch(() => {});
    return () => un?.();
  }, []);
  const { newSession, newWorktreeSession, setSession, closeSession, setSplit, swapPanes, layout, setLayout, renameSession } = useStore();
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
          <button key={x.id} role="tab" aria-selected={x.id === p.activeSession} style={x.color ? { boxShadow: `inset 0 -2px 0 ${x.color}` } : undefined} className={"stab" + (x.id === p.activeSession ? " active" : "") + (shown.has(x.id) ? " shown" : "")} onClick={() => setSession(x.id)} title={x.wt ? `Worktree ${x.wt.branch}` : x.title}>
            <span className={x.status === "working" || x.status === "waiting" ? "pulse" : "sdot"} style={{ background: STATUS[x.status] }} />
            {x.wt && <span className="wtmark" aria-label="Worktree session">⎇</span>}
            <span className="stitle" onDoubleClick={(e) => { e.stopPropagation(); const t = prompt("Rename session", x.title); if (t) renameSession(x.id, t); }}>{x.title}</span>{x.unread && <span className="count">•</span>}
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
