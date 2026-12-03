import { useEffect, useState } from "react";
import { viewRef } from "../lib/store";
import { insts } from "../lib/terms";
import { askClaude, selectionRef } from "../lib/actions";
import { Icon } from "./ui";

/** Highlight text in the editor, a terminal or Claude's own replies and a small "Ask Claude" button appears next to it. */
export function AskPopover() {
  const [pop, setPop] = useState<null | { x: number; y: number; get: () => string | null }>(null);
  useEffect(() => {
    const show = (e: MouseEvent) => {
      const t = e.target as HTMLElement | null; if (!t || t.closest(".askpop")) return;
      setTimeout(() => {
        let get: (() => string | null) | null = null;
        if (t.closest(".cm-editor") && !t.closest(".agentdiff") && !t.closest(".cm-panels")) {
          const v = viewRef.view; if (v && !v.state.selection.main.empty) get = selectionRef;
        } else if (t.closest(".xterm")) {
          for (const i of insts.values()) if (i.el.contains(t)) { const sel = i.term.getSelection(); if (sel.trim()) get = () => "Regarding this terminal output:\n```\n" + sel.trim() + "\n```\n"; }
        } else if (t.closest(".pane .stream")) {
          const sel = window.getSelection()?.toString().trim(); if (sel) get = () => "> " + sel.replace(/\n/g, "\n> ") + "\n\n";
        }
        setPop(get ? { x: Math.min(e.clientX, window.innerWidth - 150), y: Math.max(8, e.clientY - 44), get } : null);
      }, 0);
    };
    const hide = (e: Event) => { if (!(e.target as HTMLElement)?.closest?.(".askpop")) setPop(null); };
    const esc = (e: KeyboardEvent) => e.key === "Escape" && setPop(null);
    window.addEventListener("mouseup", show); window.addEventListener("mousedown", hide, true); window.addEventListener("keydown", esc); window.addEventListener("wheel", hide, { passive: true });
    return () => { window.removeEventListener("mouseup", show); window.removeEventListener("mousedown", hide, true); window.removeEventListener("keydown", esc); window.removeEventListener("wheel", hide); };
  }, []);
  if (!pop) return null;
  return (
    <div className="askpop" role="toolbar" aria-label="Selection actions" style={{ left: pop.x, top: pop.y }} onMouseDown={(e) => e.preventDefault()}>
      <button aria-label="Ask Claude" title="Put this selection into the Claude box" onClick={() => { const t = pop.get(); setPop(null); if (t) askClaude(t); }}><Icon n="spark" s={13} />Ask Claude</button>
    </div>
  );
}
