import { useEffect, useRef, useState } from "react";
import { MergeView } from "@codemirror/merge";
import { EditorView } from "@codemirror/view";
import { EditorState } from "@codemirror/state";
import { syntaxHighlighting, } from "@codemirror/language";
import { lineNumbers } from "@codemirror/view";
import { useStore, docs, Project } from "../lib/store";
import { api } from "../lib/api";
import { ternHighlight, ternTheme, kindOf, languageFor } from "../lib/editor";
import { Badge, Icon, base } from "./ui";

export function Review({ p }: { p: Project }) {
  const { setCenter, refreshGit, setOverlay, flash } = useStore();
  const files = Object.keys(p.git).filter((f) => p.git[f] !== "D");
  const [cur, setCur] = useState<string | undefined>(files[0]);
  const host = useRef<HTMLDivElement>(null);
  const mv = useRef<MergeView | null>(null);
  useEffect(() => { if (!cur || !files.includes(cur)) setCur(files[0]); }, [files.join("|")]);

  useEffect(() => {
    if (!cur || !host.current) return;
    let dead = false;
    (async () => {
      const [head, work] = await Promise.all([api.gitShowHead(p.root, cur), docs.get(cur)?.doc.toString() ?? api.readFile(cur).catch(() => "")]);
      if (dead || !host.current) return;
      host.current.innerHTML = "";
      const ext = [ternTheme, syntaxHighlighting(ternHighlight), lineNumbers(), ...languageFor(kindOf(cur))];
      mv.current?.destroy();
      mv.current = new MergeView({
        parent: host.current, a: { doc: head, extensions: [...ext, EditorView.editable.of(false), EditorState.readOnly.of(true)] }, b: { doc: work, extensions: ext },
        highlightChanges: true, gutter: true, revertControls: "a-to-b", collapseUnchanged: { margin: 3, minSize: 4 },
      });
    })();
    return () => { dead = true; mv.current?.destroy(); mv.current = null; };
  }, [cur, p.root]);

  const saveRight = async () => {
    if (!cur || !mv.current) return;
    const text = mv.current.b.state.doc.toString();
    await api.writeFile(cur, text);
    const open = docs.get(cur);
    if (open) { docs.delete(cur); await useStore.getState().reloadClean(p.id); }
    await refreshGit(p.id); flash("Saved");
  };
  const rejectFile = async () => { if (!cur) return; await api.gitRestore(p.root, cur); docs.delete(cur); await refreshGit(p.id); await useStore.getState().reloadClean(p.id); flash("Reverted " + base(cur)); };
  const stage = async () => { if (!cur) return; await api.gitAdd(p.root, cur); await refreshGit(p.id); flash("Staged " + base(cur)); };

  return (
    <section className="island editor">
      <div className="rhead">
        <button className="ghost" onClick={() => setCenter("editor")}>← Back to editor</button>
        <span className="spacer" />
        <button className="ghost" onClick={rejectFile} disabled={!cur}>Reject file</button>
        <button className="ghost" onClick={saveRight} disabled={!cur}>Save edits</button>
        <button className="ghost" onClick={stage} disabled={!cur}>Stage file</button>
        <button className="primary" onClick={() => setOverlay("commit")} disabled={!files.length}>Commit all…</button>
      </div>
      {files.length === 0 ? <div className="empty"><div><div className="big">No changes</div><div>The working tree matches HEAD.</div></div></div> : (
        <div className="rbody">
          <div className="rfiles">{files.map((f) => (
            <div key={f} className={"rfile" + (f === cur ? " active" : "")} onClick={() => setCur(f)}>
              <Badge path={f} /><div className="grow"><div className="t">{base(f)}</div><div className="s">{f.replace(p.root + "/", "").replace(base(f), "").replace(/\/$/, "")}</div></div>
              {p.touched.includes(f) && <span className="cdot" title="Edited by Claude" />}<span className="gcode">{p.git[f] === "?" ? "U" : p.git[f]}</span>
            </div>))}
          </div>
          <div className="rdiff">
            <div className="rnote"><Icon n="diff" s={14} />Left: HEAD · Right: working copy. Use the arrows in the middle to revert a hunk.</div>
            <div className="cmhost" ref={host} />
          </div>
        </div>
      )}
    </section>
  );
}
