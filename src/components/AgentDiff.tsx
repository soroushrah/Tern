import { useEffect, useRef, useState } from "react";
import { MergeView } from "@codemirror/merge";
import { EditorView, lineNumbers } from "@codemirror/view";
import { EditorState } from "@codemirror/state";
import { syntaxHighlighting } from "@codemirror/language";
import { api, Change } from "../lib/api";
import { ternHighlight, ternTheme, kindOf, languageFor } from "../lib/editor";
import { Badge, base } from "./ui";

export interface WtActions { base: string; branch: string; merged: boolean; merge: () => Promise<void>; discard: () => void }

/** Read-only diff of what an agent changed: between two checkpoints, or between a checkpoint/branch point and the files right now. */
export function AgentDiff({ cwd, title, a, b, files: given, onClose, wt }: { cwd: string; title: string; a: string; b?: string; files: Change[]; onClose: () => void; wt?: WtActions }) {
  const [files, setFiles] = useState<Change[]>(given);
  const [cur, setCur] = useState<string | undefined>(given[0]?.path);
  const [busy, setBusy] = useState(false);
  const host = useRef<HTMLDivElement>(null);
  const mv = useRef<MergeView | null>(null);
  const load = () => api.checkpointFiles(cwd, a, b).then((f) => { setFiles(f); setCur((c) => (c && f.some((x) => x.path === c) ? c : f[0]?.path)); }).catch(() => setFiles([]));
  useEffect(() => { if (!given.length) void load(); }, []);
  useEffect(() => {
    if (!cur || !host.current) return;
    let dead = false;
    (async () => {
      const [left, right] = await Promise.all([api.gitShowRev(cwd, a, cur), b ? api.gitShowRev(cwd, b, cur) : api.readFile(cur).catch(() => "")]);
      if (dead || !host.current) return;
      host.current.innerHTML = "";
      const ext = [ternTheme, syntaxHighlighting(ternHighlight), lineNumbers(), EditorView.editable.of(false), EditorState.readOnly.of(true), ...languageFor(kindOf(cur))];
      mv.current?.destroy();
      mv.current = new MergeView({ parent: host.current, a: { doc: left, extensions: ext }, b: { doc: right, extensions: ext }, highlightChanges: true, gutter: true, collapseUnchanged: { margin: 3, minSize: 4 } });
    })();
    return () => { dead = true; mv.current?.destroy(); mv.current = null; };
  }, [cur, a, b, cwd]);
  const rel = (f: string) => (f.startsWith(cwd + "/") ? f.slice(cwd.length + 1) : f);
  return (
    <div className="scrim" onMouseDown={onClose}>
      <div className="modal agentdiff" role="dialog" aria-label="Changes" onMouseDown={(e) => e.stopPropagation()} onKeyDown={(e) => e.key === "Escape" && onClose()} tabIndex={-1} ref={(el) => el?.focus()}>
        <div className="adhead">
          <div className="adtitle"><b>{title}</b><span>{files.length} file{files.length === 1 ? "" : "s"} changed</span></div>
          <span className="spacer" />
          {wt && !wt.merged && <button className="ghost" onClick={() => { if (confirm(`Discard this worktree and everything the agent changed in it?`)) wt.discard(); }}>Discard</button>}
          {wt && <button className="primary" disabled={busy || !files.length} onClick={async () => { setBusy(true); await wt.merge(); setBusy(false); void load(); }}>{wt.merged ? "Merge new changes" : `Merge into ${wt.base}`}</button>}
          <button className="ghost" onClick={onClose}>Close</button>
        </div>
        {files.length === 0 ? <div className="empty"><div><div className="big">No changes</div><div>Nothing differs yet.</div></div></div> : (
          <div className="rbody">
            <div className="rfiles">{files.map((f) => (
              <div key={f.path} className={"rfile" + (f.path === cur ? " active" : "")} onClick={() => setCur(f.path)}>
                <Badge path={f.path} /><div className="grow"><div className="t">{base(f.path)}</div><div className="s">{rel(f.path).replace(base(f.path), "").replace(/\/$/, "")}</div></div>
                <span className="gcode">{f.code === "A" ? "A" : f.code === "D" ? "D" : "M"}</span>
              </div>))}
            </div>
            <div className="rdiff"><div className="cmhost" ref={host} /></div>
          </div>
        )}
      </div>
    </div>
  );
}
