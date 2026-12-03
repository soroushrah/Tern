import { createContext, useContext, useEffect, useState } from "react";
import { useStore } from "../lib/store";
import type { Msg, Question, Todo, Usage } from "../lib/claude";
import { Icon } from "./ui";
import { Rich, CodeBlock, openMention, resolveMention } from "./Markdown";
import { FilePreview, canPreview } from "./Rich";
import { copyText } from "../lib/clipboard";

type Tool = Extract<Msg, { kind: "tool" }>;
/** Opens a sub-agent in its own view; and "expand all" (the CLI's Ctrl+O transcript mode). */
export const OpenAgent = createContext<(id: string) => void>(() => {});
export const ExpandAll = createContext(false);
export const SidCtx = createContext("");
/** Seconds since a tool started, ticking — so a long command is visibly alive, not hidden behind a spinner. */
export function Elapsed({ t0 }: { t0?: number }) { const [, tick] = useState(0); useEffect(() => { const i = setInterval(() => tick((n) => n + 1), 1000); return () => clearInterval(i); }, []); return t0 ? <span className="dur live">{fmtMs(Date.now() - t0)}</span> : null; }
/** Every sub-agent in a conversation, nested ones included, in the order they started. */
export function collectAgents(list: Msg[]): Tool[] { const out: Tool[] = []; for (const m of list) if (m.kind === "tool") { if (m.agent) out.push(m); if (m.kids) out.push(...collectAgents(m.kids)); } return out; }
const FILE_TOOLS = ["Read", "Write", "Edit", "MultiEdit", "NotebookEdit"];
export const fmtK = (n: number) => (n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1000 ? (n / 1000).toFixed(n >= 1e5 ? 0 : 1) + "k" : String(n));
export const fmtMs = (ms: number) => (ms < 1000 ? `${Math.round(ms)}ms` : ms < 60000 ? `${(ms / 1000).toFixed(ms < 10000 ? 1 : 0)}s` : `${Math.floor(ms / 60000)}m ${Math.round((ms % 60000) / 1000)}s`);
export const fmtCost = (c: number) => (c < 0.005 ? "<$0.01" : "$" + c.toFixed(2));

export function Thinking({ m, live }: { m: Extract<Msg, { kind: "thinking" }>; live: boolean }) {
  const [open, setOpen] = useState<boolean | null>(null);
  const all = useContext(ExpandAll);
  const expanded = open ?? ((!!m.streaming && live) || all);
  return (
    <div className={"think" + (m.streaming ? " live" : "")}>
      <button className="thead" aria-expanded={expanded} onClick={() => setOpen(!expanded)}>
        {m.streaming ? <span className="spin" /> : <Icon n="chev" s={12} />}
        <span>{m.streaming ? "Thinking…" : `Thought${m.ms ? ` for ${fmtMs(m.ms)}` : ""}`}</span>
      </button>
      {expanded && m.text && <div className="tbody">{m.text}</div>}
    </div>
  );
}

function Dots({ s }: { s: Tool["state"] }) {
  return s === "run" ? <span className="spin" aria-label="running" /> : s === "err" ? <Icon n="x" s={13} c="var(--red)" /> : s === "stopped" ? <span className="stopmark" title="Stopped">■</span> : <Icon n="check" s={13} c="var(--green)" />;
}
const pretty = (o: unknown) => { try { return JSON.stringify(o, null, 2); } catch { return String(o); } };

export function Thread({ list, live, showThinking }: { list: Msg[]; live: boolean; showThinking: boolean }) {
  return <>{list.map((m, i) => m.kind === "text" ? <Rich key={i} text={m.text} streaming={m.streaming} /> : m.kind === "thinking" ? (showThinking || !m.streaming) && <Thinking key={i} m={m} live={live && showThinking} /> : m.kind === "tool" ? <ToolCard key={m.id || i} m={m} live={live} showThinking={showThinking} /> : null)}</>;
}

export function AgentView({ m, all, onOpen, onClose, live }: { m: Tool; all: Tool[]; onOpen: (id: string) => void; onClose: () => void; live: boolean }) {
  const a = m.agent!;
  return (
    <div className="screen agentview" role="dialog" aria-label={`Sub-agent: ${a.description}`}>
      <div className="shead"><button className="chip" aria-label="Back to the main conversation" onClick={onClose}>← Main</button>
        <b className="atitle">{a.description || "Sub-agent"}</b><span className="atype">{a.type}</span><span className="spacer" /><button className="iconbtn" aria-label="Close" onClick={onClose}>✕</button></div>
      {all.length > 1 && <div className="atabs" role="tablist" aria-label="Sub-agents">{all.map((x) => <button key={x.id} role="tab" aria-selected={x.id === m.id} className={"atab" + (x.id === m.id ? " on" : "")} onClick={() => onOpen(x.id)}><span className={"adot " + (x.agent!.status)} />{x.agent!.description || x.agent!.type}</button>)}</div>}
      <div className="sbody ai-body">
        <div className="ameta2"><span className={"astatus " + a.status}>{a.status === "running" ? "Running…" : a.status === "done" ? "Finished" : a.status === "failed" ? "Failed" : "Stopped"}</span><span>{fmtK(a.tokens)} tokens</span><span>{a.tools} tool call{a.tools === 1 ? "" : "s"}</span>{a.ms > 0 && <span>{fmtMs(a.ms)}</span>}</div>
        {typeof m.input?.prompt === "string" && <details className="aprompt"><summary>Task given to this agent</summary><div className="tbody">{String(m.input.prompt)}</div></details>}
        {a.status === "running" && a.last && <div className="alast"><span className="spin" /> {a.last}</div>}
        <Thread list={m.kids ?? []} live={live} showThinking />
        {m.kids?.length === 0 && a.status === "running" && <div className="small">Waiting for the agent's first step…</div>}
        {m.result && <div className="aresult"><div className="small">Final result handed back</div><Rich text={m.result} /></div>}
      </div>
    </div>
  );
}

export function ToolCard({ m, live, showThinking }: { m: Tool; live: boolean; showThinking: boolean }) {
  const [open0, setOpen] = useState<boolean | null>(null); const [prev, setPrev] = useState(false);
  const all = useContext(ExpandAll); const openAgent = useContext(OpenAgent);
  const sid = useContext(SidCtx); const bg = useStore((x) => x.backgroundTool);
  const running = m.state === "run";
  const open = open0 ?? ((all || running) && !m.agent);
  const a = m.agent;
  const isFile = FILE_TOOLS.includes(m.name) && m.summary;
  const cmd = m.name === "Bash" ? String(m.input?.command ?? "") : "";
  const dur = m.ms ? fmtMs(m.ms) : "";
  return (
    <div className={"tool tc " + m.state + (a ? " agent" : "")}>
      <button className="trow2" aria-expanded={open} onClick={() => (a ? openAgent(m.id) : setOpen(!open))}>
        <Dots s={m.state} />
        <b>{a ? "Agent" : m.name}</b>
        {a ? <span className="tgt">{a.description || m.summary}</span> : isFile ? <a href="#" className="tgt file" title="Open in Tern" onClick={(e) => { e.preventDefault(); e.stopPropagation(); openMention(m.summary); }}>{m.summary}</a> : <span className="tgt">{m.summary}</span>}
        {isFile && <span className="grow" />}
        {a && <span className="atype">{a.type}</span>}
        {a && <span className="ameta">{fmtK(a.tokens)} tokens · {a.tools} tool{a.tools === 1 ? "" : "s"}{a.ms ? ` · ${fmtMs(a.ms)}` : ""}</span>}
        {!a && isFile && m.state === "done" && canPreview(m.summary) && <span role="button" className="tprev" aria-label="Preview file" onClick={(e) => { e.stopPropagation(); setPrev(true); }}>Preview</span>}
        {!a && running && <Elapsed t0={m.t0} />}
        {!a && running && m.name === "Bash" && m.id && !m.id.startsWith("sh-") && <span role="button" className="tprev" aria-label="Run in background" title="Keep it running and let Claude continue (Ctrl+B)" onClick={(e) => { e.stopPropagation(); void bg(sid, m.id); }}>Background</span>}
        {!a && !running && dur && <span className="dur">{dur}</span>}
        {a ? <span className="aopen">Open ↗</span> : <span className={"chev" + (open ? " open" : "")}><Icon n="chev" s={12} /></span>}
      </button>
      {prev && resolveMention(m.summary) && <FilePreview path={resolveMention(m.summary)!} onClose={() => setPrev(false)} />}
      {a && a.status === "running" && a.last && <div className="alast"><span className="spin" /> {a.last}</div>}
      {m.diff && !open && <div className="mini"><div className="del">− {m.diff.del}</div><div className="add">+ {m.diff.add}</div></div>}
      {open && (
        <div className="tdetail">
          {cmd ? <CodeBlock lang="bash" code={"$ " + cmd} /> : m.input && Object.keys(m.input).length > 0 && !m.diff && <CodeBlock lang="input" code={pretty(m.input)} />}
          {m.diff && <div className="mini big"><div className="del">− {m.diff.del}</div><div className="add">+ {m.diff.add}</div></div>}
          {m.result && <CodeBlock lang={m.state === "err" ? "error" : "result"} code={m.result.length > 4000 ? m.result.slice(0, 4000) + `\n… ${m.result.length - 4000} more characters` : m.result} />}
        </div>
      )}
      {m.kids && m.kids.length > 0 && !a && <div className="kids"><Thread list={m.kids} live={live} showThinking={showThinking} /></div>}
    </div>
  );
}

const inputPreview = (tool: string, input: Record<string, unknown>) => {
  if (tool === "Bash") return String(input.command ?? "");
  const f = input.file_path ?? input.path ?? input.url ?? input.pattern; if (f) return String(f);
  return pretty(input).slice(0, 400);
};

export function PermCard({ m, onAnswer }: { m: Extract<Msg, { kind: "perm" }>; onAnswer: (d: "allow" | "allowAlways" | "deny") => void }) {
  const pending = m.state === "pending";
  return (
    <div className={"card perm " + m.state} role="group" aria-label={`Permission: ${m.tool}`}>
      <div className="chead"><Icon n="lock" s={13} /><b>{pending ? "Claude wants to use" : m.state === "allowed" ? "Allowed" : "Denied"}</b><code>{m.tool}</code></div>
      <div className="cbody"><code className="pv">{inputPreview(m.tool, m.input)}</code>
        {m.tool === "Write" && typeof m.input.content === "string" && <CodeBlock lang="new file" code={String(m.input.content).slice(0, 1500)} />}
      </div>
      {pending && <div className="cacts">
        <button className="primary" onClick={() => onAnswer("allow")}>Allow</button>
        {m.suggestions && m.suggestions.length > 0 && <button className="chip" onClick={() => onAnswer("allowAlways")}>Allow for this session</button>}
        <button className="chip deny" onClick={() => onAnswer("deny")}>Deny</button>
      </div>}
      {!pending && m.note === "always" && <div className="cnote">Allowed for the rest of this session</div>}
    </div>
  );
}

export function AskCard({ m, onAnswer }: { m: Extract<Msg, { kind: "ask" }>; onAnswer: (a: Record<string, string>) => void }) {
  const [pick, setPick] = useState<Record<string, string[]>>({});
  const [other, setOther] = useState<Record<string, string>>({});
  const pending = m.state === "pending";
  const toggle = (q: Question, label: string) => setPick((p) => { const cur = p[q.question] ?? []; return { ...p, [q.question]: q.multiSelect ? (cur.includes(label) ? cur.filter((x) => x !== label) : [...cur, label]) : [label] }; });
  const ready = m.questions.every((q) => (pick[q.question]?.length ?? 0) > 0 || other[q.question]?.trim());
  const submit = () => onAnswer(Object.fromEntries(m.questions.map((q) => [q.question, [...(pick[q.question] ?? []), ...(other[q.question]?.trim() ? [other[q.question].trim()] : [])].join(", ")])));
  return (
    <div className={"card ask " + m.state} role="group" aria-label="Claude has a question">
      {m.questions.map((q) => (
        <div key={q.question} className="qrow">
          <div className="chead"><Icon n="help" s={13} />{q.header && <span className="qh">{q.header}</span>}<b>{q.question}</b></div>
          <div className="qopts">
            {q.options.map((o) => {
              const on = pending ? (pick[q.question] ?? []).includes(o.label) : (m.answers?.[q.question] ?? "").split(", ").includes(o.label);
              return <button key={o.label} disabled={!pending} aria-pressed={on} className={"qopt" + (on ? " on" : "")} onClick={() => toggle(q, o.label)}><span className="ql">{o.label}</span>{o.description && <small>{o.description}</small>}</button>;
            })}
            {pending && <input className="qother" placeholder="Other…" aria-label={`Other answer for ${q.header || q.question}`} value={other[q.question] ?? ""} onChange={(e) => setOther({ ...other, [q.question]: e.target.value })} />}
          </div>
        </div>
      ))}
      {pending ? <div className="cacts"><button className="primary" disabled={!ready} onClick={submit}>Answer</button></div> : <div className="cnote">Answered</div>}
    </div>
  );
}

export function PlanCard({ m, onAnswer }: { m: Extract<Msg, { kind: "plan" }>; onAnswer: (d: "allow" | "allowAlways" | "deny", note?: string) => void }) {
  const [fb, setFb] = useState(""); const [rev, setRev] = useState(false);
  const pending = m.state === "pending";
  return (
    <div className={"card plan " + m.state} role="group" aria-label="Plan">
      <div className="chead"><Icon n="list" s={13} /><b>{pending ? "Claude's plan" : m.state === "approved" ? "Plan approved" : "Plan not approved"}</b></div>
      <div className="cbody"><Rich text={m.plan} /></div>
      {pending && !rev && <div className="cacts">
        <button className="primary" onClick={() => onAnswer("allowAlways")}>Approve · auto-edit</button>
        <button className="chip" onClick={() => onAnswer("allow")}>Approve · ask each time</button>
        <button className="chip deny" onClick={() => setRev(true)}>Keep planning…</button>
      </div>}
      {pending && rev && <div className="cacts col">
        <textarea className="fb" aria-label="What should change in the plan?" placeholder="What should change?" value={fb} onChange={(e) => setFb(e.target.value)} />
        <div><button className="primary" onClick={() => onAnswer("deny", fb)}>Send feedback</button> <button className="chip" onClick={() => setRev(false)}>Back</button></div>
      </div>}
      {m.feedback && <div className="cnote">“{m.feedback}”</div>}
    </div>
  );
}

export function TurnFooter({ m, onCopy, onRetry, onFork }: { m: Extract<Msg, { kind: "turn" }>; onCopy: () => void; onRetry: () => void; onFork: () => void }) {
  const u = m.usage;
  return (
    <div className="turn" role="group" aria-label="Turn summary">
      <span>{fmtMs(m.ms)}</span><span>{fmtCost(m.cost)}</span>
      <span title="Fresh input tokens + cache reads/writes">{fmtK(u.input + u.cacheRead + u.cacheWrite)} in</span>
      <span>{fmtK(u.output)} out</span>
      {u.thinking > 0 && <span>{fmtK(u.thinking)} thinking</span>}
      {u.cacheRead > 0 && <span title="Served from the prompt cache">{fmtK(u.cacheRead)} cached</span>}
      <span className="spacer" />
      <button className="tact" aria-label="Copy reply" title="Copy this reply" onClick={onCopy}>Copy</button>
      <button className="tact" aria-label="Retry" title="Ask the same thing again" onClick={onRetry}>Retry</button>
      <button className="tact" aria-label="Fork conversation" title="Branch the conversation from here" onClick={onFork}>Fork</button>
    </div>
  );
}

export function TodoPanel({ todos }: { todos: Todo[] }) {
  const [open, setOpen] = useState(true);
  const done = todos.filter((t) => t.status === "completed").length;
  if (!todos.length) return null;
  const cur = todos.find((t) => t.status === "in_progress");
  return (
    <div className="todos" role="group" aria-label="Plan progress">
      <button className="thead" aria-expanded={open} onClick={() => setOpen(!open)}><Icon n="list" s={12} /><span>{done}/{todos.length} {cur ? "· " + (cur.activeForm || cur.content) : "done"}</span><span className={"chev" + (open ? " open" : "")}><Icon n="chev" s={12} /></span></button>
      {open && <ul>{todos.map((t, i) => <li key={i} className={t.status}><span className="tdot">{t.status === "completed" ? "✓" : t.status === "in_progress" ? "›" : "○"}</span>{t.content}</li>)}</ul>}
    </div>
  );
}

/** Round meter: how full the context window is. */
export function ContextRing({ used, window: win, onClick }: { used?: number; window?: number; onClick?: () => void }) {
  if (!used || !win) return null;
  const f = Math.min(1, used / win); const r = 7; const c = 2 * Math.PI * r;
  return (
    <button className={"ring" + (f > 0.85 ? " hot" : f > 0.6 ? " warm" : "")} onClick={onClick} aria-label={`Context ${Math.round(f * 100)}% full`} title={`${fmtK(used)} of ${fmtK(win)} tokens in context (${Math.round(f * 100)}%). Click for details.`}>
      <svg width="18" height="18" viewBox="0 0 18 18"><circle cx="9" cy="9" r={r} className="rbg" /><circle cx="9" cy="9" r={r} className="rfg" strokeDasharray={`${c * f} ${c}`} transform="rotate(-90 9 9)" /></svg>
    </button>
  );
}

export const pct = (u: number) => Math.round((u > 1 ? u : u * 100));
export const untilReset = (at: number) => { const s = at - Date.now() / 1000; if (s <= 0) return "now"; const h = Math.floor(s / 3600); return h >= 48 ? `${Math.round(h / 24)}d` : h >= 1 ? `${h}h ${Math.round((s % 3600) / 60)}m` : `${Math.max(1, Math.round(s / 60))}m`; };

export function usageLine(u: Usage) { return `${fmtK(u.input + u.cacheRead + u.cacheWrite)} in · ${fmtK(u.output)} out`; }
export { copyText };
