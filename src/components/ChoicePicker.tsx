import { useEffect, useMemo, useRef, useState } from "react";
import { Icon } from "./ui";

export interface Choice { id: string; name: string; desc?: string; badge?: string; on?: boolean }

/** A keyboard-first list like /resume: type to filter, ↑/↓ move, Enter picks, Esc closes. Typing an unknown value can be offered as "custom". */
export function ChoicePicker({ title, placeholder, items, note, onPick, onClose, custom }: {
  title: string; placeholder: string; items: Choice[]; note?: string; onPick: (c: Choice) => void; onClose: () => void; custom?: (q: string) => Choice | null;
}) {
  const [q, setQ] = useState(""); const input = useRef<HTMLInputElement>(null); const list = useRef<HTMLDivElement>(null);
  const [sel, setSel] = useState(() => Math.max(0, items.findIndex((i) => i.on)));
  useEffect(() => { const ts = [0, 60, 200].map((d) => setTimeout(() => input.current?.focus(), d)); return () => ts.forEach(clearTimeout); }, []);
  const shown = useMemo(() => {
    const f = q.trim().toLowerCase(); const r = items.filter((i) => !f || (i.name + " " + i.id + " " + (i.desc ?? "")).toLowerCase().includes(f));
    const c = f && custom ? custom(q.trim()) : null; return c && !r.some((i) => i.id === c.id) ? [...r, c] : r;
  }, [items, q, custom]);
  const first = useRef(true);
  useEffect(() => { if (first.current) { first.current = false; return; } setSel(0); }, [q]);
  useEffect(() => { if (sel >= shown.length) setSel(Math.max(0, shown.length - 1)); }, [shown.length, sel]);
  useEffect(() => { list.current?.querySelector(".mrow.sel")?.scrollIntoView({ block: "nearest" }); }, [sel]);
  // the items can arrive late (list from Claude Code): put the cursor on the current one once
  const placed = useRef(false);
  useEffect(() => { if (!placed.current && items.some((i) => i.on)) { placed.current = true; setSel(items.findIndex((i) => i.on)); } }, [items]);
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); setSel((s) => Math.min(shown.length - 1, s + 1)); }
      else if (e.key === "ArrowUp") { e.preventDefault(); e.stopPropagation(); setSel((s) => Math.max(0, s - 1)); }
      else if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); if (shown[sel]) onPick(shown[sel]); }
      else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); }
      else if (document.activeElement !== input.current && (e.key.length === 1 || e.key === "Backspace")) input.current?.focus();
    };
    window.addEventListener("keydown", h, true); return () => window.removeEventListener("keydown", h, true);
  }, [shown, sel, onPick, onClose]);
  return (
    <div className="scrim" onMouseDown={onClose}>
      <div className="modal" role="dialog" aria-label={title} onMouseDown={(e) => e.stopPropagation()} style={{ width: 640 }}>
        <div className="mhead"><Icon n="chat" s={18} c="var(--clay)" />
          <input ref={input} value={q} onChange={(e) => setQ(e.target.value)} placeholder={placeholder} aria-label={"Filter " + title} /><kbd>esc</kbd></div>
        {note && <div className="small" style={{ padding: "0 16px 6px" }}>{note}</div>}
        <div className="mlist rlist" role="listbox" aria-label={title} ref={list}>
          {shown.length === 0 && <div className="mempty">Nothing matches</div>}
          {shown.map((c, i) => (
            <div key={c.id || "default"} role="option" aria-selected={i === sel} className={"mrow tall" + (i === sel ? " sel" : "")} onMouseMove={() => setSel(i)} onClick={() => onPick(c)}>
              <div className="grow"><div className="rtitle">{c.name}</div>{c.desc && <div className="rmeta">{c.desc}</div>}</div>
              {c.badge && <span className="rtime">{c.badge}</span>}{c.on && <span className="mchk">✓</span>}
            </div>
          ))}
        </div>
        <div className="mfoot"><span><kbd>↑↓</kbd> navigate</span><span><kbd>⏎</kbd> choose</span><span><kbd>esc</kbd> close</span><span className="spacer" /><span>{shown.length} of {items.length}</span></div>
      </div>
    </div>
  );
}
