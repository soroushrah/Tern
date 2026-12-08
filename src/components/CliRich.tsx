import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { readLog, SessionLog } from "../lib/clilog";
import { Rich } from "./Markdown";
import { Thinking, ToolCard, fmtK, ContextRing } from "./chat";

/** Follows a CLI session's log while it runs (faster while the panel is open). */
export function useSessionLog(cwd: string, sid: string, open: boolean): SessionLog | null {
  const [log, setLog] = useState<SessionLog | null>(null); const sig = useRef("");
  useEffect(() => {
    let dead = false;
    const tick = async () => {
      try { const lines = await api.claudeTranscript(cwd, sid); const s = lines.length + ":" + (lines[lines.length - 1]?.length ?? 0) + (lines[lines.length - 1] ?? "").slice(-64);
        if (!dead && s !== sig.current) { sig.current = s; setLog(readLog(lines, cwd)); } } catch { /* not there yet */ }
    };
    void tick(); const i = setInterval(tick, open ? 1500 : 5000);
    return () => { dead = true; clearInterval(i); };
  }, [cwd, sid, open]);
  return log;
}

const shortModel = (m?: string) => (m ?? "").replace(/^claude-/, "").replace(/-\d{8}$/, "");
export function CliContext({ log }: { log: SessionLog | null }) {
  if (!log || !log.context) return null;
  return <span className="clictx" title={`Context: ${fmtK(log.context)} of ${fmtK(log.window)} tokens · ${shortModel(log.model)}`}><ContextRing used={log.context} window={log.window} />{Math.round((log.context / log.window) * 100)}%</span>;
}

/** The same session drawn richly: rendered markdown, tool cards with results and diffs, thinking, tokens per turn. ⌘F searches all of it. */
export function CliRich({ log, findOpen, onCloseFind }: { log: SessionLog | null; findOpen: boolean; onCloseFind: () => void }) {
  const box = useRef<HTMLDivElement>(null); const stick = useRef(true);
  const [q, setQ] = useState(""); const [hit, setHit] = useState({ n: 0, cur: 0 }); const ranges = useRef<Range[]>([]);
  useLayoutEffect(() => { const el = box.current; if (el && stick.current) el.scrollTop = el.scrollHeight; }, [log]);
  // search: highlight every match in place, Enter / ⇧Enter step through them
  useEffect(() => {
    const H = (CSS as unknown as { highlights?: Map<string, unknown> }).highlights; const HL = (window as unknown as { Highlight?: new (...r: Range[]) => unknown }).Highlight;
    const clear = () => { H?.delete("clifind"); H?.delete("clifind-cur"); };
    const el = box.current; if (!el || !findOpen || !q.trim()) { clear(); ranges.current = []; setHit({ n: 0, cur: 0 }); return clear; }
    const needle = q.toLowerCase(); const rs: Range[] = [];
    const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let n = w.nextNode() as Text | null; n; n = w.nextNode() as Text | null) { const t = n.data.toLowerCase(); for (let i = t.indexOf(needle); i >= 0; i = t.indexOf(needle, i + needle.length)) { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + needle.length); rs.push(r); } }
    ranges.current = rs; const cur = Math.max(0, rs.length - 1); setHit({ n: rs.length, cur });
    if (H && HL) { H.set("clifind", new HL(...rs)); if (rs[cur]) H.set("clifind-cur", new HL(rs[cur])); }
    rs[cur]?.startContainer.parentElement?.scrollIntoView({ block: "center" }); stick.current = false;
    return clear;
  }, [q, findOpen, log]);
  const step = (d: number) => { const rs = ranges.current; if (!rs.length) return; const cur = (hit.cur + d + rs.length) % rs.length; setHit({ n: rs.length, cur });
    const H = (CSS as unknown as { highlights?: Map<string, unknown> }).highlights; const HL = (window as unknown as { Highlight?: new (...r: Range[]) => unknown }).Highlight;
    if (H && HL) H.set("clifind-cur", new HL(rs[cur])); rs[cur].startContainer.parentElement?.scrollIntoView({ block: "center" }); };

  let turn = -1;
  const out: React.ReactNode[] = [];
  const footer = (k: number) => { const t = log?.turns[k]; if (!t) return null;
    return <div key={"f" + k} className="cliturn" title={`${t.input + t.cacheRead + t.cacheWrite} tokens in (${t.cacheRead} from cache) · ${t.output} out · context ${t.context}`}>{fmtK(t.input + t.cacheRead + t.cacheWrite)} in · {fmtK(t.output)} out{t.cacheRead ? ` · ${fmtK(t.cacheRead)} cached` : ""}{t.model ? ` · ${shortModel(t.model)}` : ""}</div>; };
  (log?.msgs ?? []).forEach((m, i) => {
    if (m.kind === "user") { if (turn >= 0) out.push(footer(turn)); turn++; out.push(<div key={i} className="user">{m.text}</div>); }
    else if (m.kind === "text") out.push(<Rich key={i} text={m.text} />);
    else if (m.kind === "thinking") out.push(<Thinking key={i} m={m} live={false} />);
    else if (m.kind === "tool") out.push(<ToolCard key={m.id || i} m={m} live={false} showThinking />);
  });
  if (turn >= 0) out.push(footer(turn));

  return (
    <div className="clirich" aria-label="Rich view of this session">
      {findOpen && <div className="fbar" role="search">
        <input autoFocus value={q} placeholder="Search this conversation" aria-label="Search this conversation" onChange={(e) => setQ(e.target.value)}
          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); } else if (e.key === "Escape") { e.preventDefault(); setQ(""); onCloseFind(); } }} />
        <span className="fcount">{q.trim() ? (hit.n ? `${hit.cur + 1} / ${hit.n}` : "no matches") : ""}</span>
        <button className="iconbtn" aria-label="Close search" onClick={() => { setQ(""); onCloseFind(); }}>✕</button></div>}
      <div className="ai clirichbody" ref={box} onScroll={(e) => { const el = e.currentTarget; stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40; }}>
        {!log ? <div className="mu">Waiting for the session to start…</div> : !log.msgs.length ? <div className="mu">Nothing yet — the conversation shows here as it happens.</div> : out}
      </div>
    </div>
  );
}
