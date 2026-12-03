import { useEffect, useMemo, useRef, useState } from "react";
import type { Hist } from "../lib/api";
import { Icon } from "./ui";

const DAY = 86400;
function group(t: number): string {
  const d = new Date(); d.setHours(0, 0, 0, 0); const today = d.getTime() / 1000;
  if (t >= today) return "Today";
  if (t >= today - DAY) return "Yesterday";
  if (t >= today - 7 * DAY) return "Previous 7 days";
  return "Older";
}
const when = (t: number) => {
  const d = new Date(t * 1000), now = new Date();
  const mins = Math.round((now.getTime() - d.getTime()) / 60000);
  if (mins < 1) return "just now";
  if (mins < 60) return `${mins} min ago`;
  if (d.toDateString() === now.toDateString()) return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return d.toLocaleDateString([], { month: "short", day: "numeric" });
};

export function ResumePicker({ hist, onPick, onClose }: { hist: Hist[]; onPick: (h: Hist) => void; onClose: () => void }) {
  const [q, setQ] = useState(""); const [sel, setSel] = useState(0);
  const input = useRef<HTMLInputElement>(null); const list = useRef<HTMLDivElement>(null);
  // Focus the filter box (retry: WKWebView can drop the first focus() while the opening key event is still being handled).
  useEffect(() => { const ts = [0, 60, 200].map((d) => setTimeout(() => input.current?.focus(), d)); return () => ts.forEach(clearTimeout); }, []);
  const shown = useMemo(() => hist.filter((h) => !q.trim() || h.title.toLowerCase().includes(q.trim().toLowerCase()) || h.branch.toLowerCase().includes(q.trim().toLowerCase())), [hist, q]);
  useEffect(() => setSel(0), [q]);
  useEffect(() => { list.current?.querySelector(".mrow.sel")?.scrollIntoView({ block: "nearest" }); }, [sel]);
  const rows: ({ head: string } | { h: Hist; i: number })[] = [];
  let last = "";
  shown.forEach((h, i) => { const g = group(h.mtime); if (g !== last) { rows.push({ head: g }); last = g; } rows.push({ h, i }); });
  // Keyboard works whether or not the input has focus: handled on window in the capture phase while the picker is open.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); setSel((s) => Math.min(shown.length - 1, s + 1)); }
      else if (e.key === "ArrowUp") { e.preventDefault(); e.stopPropagation(); setSel((s) => Math.max(0, s - 1)); }
      else if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); if (shown[sel]) onPick(shown[sel]); }
      else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); }
      else if (document.activeElement !== input.current && (e.key.length === 1 || e.key === "Backspace")) input.current?.focus(); // typing starts filtering
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, [shown, sel, onPick, onClose]);
  return (
    <div className="scrim" onMouseDown={onClose}>
      <div className="modal" role="dialog" aria-label="Resume a session" onMouseDown={(e) => e.stopPropagation()} style={{ width: 640 }}>
        <div className="mhead"><Icon n="chat" s={18} c="var(--clay)" />
          <input ref={input} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Resume a conversation…" aria-label="Filter sessions" /><kbd>esc</kbd></div>
        <div className="mlist rlist" role="listbox" ref={list}>
          {shown.length === 0 && <div className="mempty">{hist.length ? "No matching sessions" : "No earlier sessions for this project yet"}</div>}
          {rows.map((r) => "head" in r ? <div key={"h" + r.head} className="rgroup">{r.head}</div> : (
            <div key={r.h.id} role="option" aria-selected={r.i === sel} className={"mrow tall" + (r.i === sel ? " sel" : "")} onMouseMove={() => setSel(r.i)} onClick={() => onPick(r.h)}>
              <span className="ravatar"><Icon n="chat" s={14} /></span>
              <div className="grow"><div className="rtitle">{r.h.title}</div>
                <div className="rmeta">{r.h.turns} {r.h.turns === 1 ? "message" : "messages"}{r.h.branch && <><i>·</i><Icon n="branch" s={11} />{r.h.branch}</>}</div></div>
              <span className="rtime">{when(r.h.mtime)}</span>
            </div>
          ))}
        </div>
        <div className="mfoot"><span><kbd>↑↓</kbd> navigate</span><span><kbd>⏎</kbd> resume</span><span><kbd>esc</kbd> close</span><span className="spacer" /><span>{shown.length} of {hist.length}</span></div>
      </div>
    </div>
  );
}
