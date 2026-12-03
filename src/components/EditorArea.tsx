import { useEffect, useRef } from "react";
import { EditorView } from "@codemirror/view";
import { EditorState } from "@codemirror/state";
import { useStore, docs, viewRef, Project } from "../lib/store";
import { Badge, Icon, base } from "./ui";
import { kindOf } from "../lib/editor";

const LANG: Record<string, string> = { php: "PHP", blade: "Blade", ts: "TypeScript", tsx: "TypeScript", js: "JavaScript", py: "Python", rs: "Rust", json: "JSON", md: "Markdown", yml: "YAML", sql: "SQL", css: "CSS", html: "HTML", toml: "TOML", sh: "Shell", env: "Env", xml: "XML", vue: "Vue", lock: "Lock", file: "Text" };
export const langName = (p?: string) => (p ? LANG[kindOf(p)] : "");

export function EditorArea({ p }: { p: Project }) {
  const host = useRef<HTMLDivElement>(null);
  const active = p.active;
  const claudeFiles = new Set(p.touched);

  useEffect(() => {
    if (!host.current) return;
    const view = new EditorView({
      parent: host.current,
      state: EditorState.create({ doc: "" }),
      dispatchTransactions(trs, v) {
        v.update(trs);
        const st = useStore.getState();
        const proj = st.projects.find((x) => x.id === st.activeId);
        if (trs.some((t) => t.docChanged) && proj?.active) {
          docs.set(proj.active, v.state);
          if (st.settings.autoSave) st.autoSave(proj.active);
          if (!proj.tabs.find((t) => t.path === proj.active)?.dirty)
            useStore.setState((s) => ({ projects: s.projects.map((x) => (x.id === proj.id ? { ...x, tabs: x.tabs.map((t) => (t.path === x.active ? { ...t, dirty: true } : t)) } : x)) }));
        }
        const head = v.state.selection.main.head;
        const line = v.state.doc.lineAt(head);
        useStore.setState({ cursor: { line: line.number, col: head - line.from + 1 } });
      },
    });
    viewRef.view = view;
    return () => { view.destroy(); viewRef.view = null; };
  }, []);

  useEffect(() => {
    const v = viewRef.view; if (!v) return;
    const st = active ? docs.get(active) : undefined;
    if (st && v.state !== st) v.setState(st);
    if (st) v.focus();
  }, [active, p.id]);

  const { closeTab, closeOtherTabs, openFile } = useStore();
  const crumbs = active ? active.replace(p.root + "/", "").split("/") : [];
  return (
    <section className="island editor">
      <div className="tabs" role="tablist">
        {p.tabs.map((t) => (
          <div key={t.path} role="tab" aria-selected={t.path === active} className={"tab" + (t.path === active ? " active" : "")} onClick={() => openFile(t.path)}>
            <Badge path={t.path} />{base(t.path)}
            {claudeFiles.has(t.path) ? <span className="cdot" /> : t.dirty ? <span className="cdot" style={{ background: "var(--amber)" }} /> : null}
            <span className="x" role="button" aria-label={`Close ${base(t.path)}`} title="Close · ⌥-click closes all other tabs" onClick={(e) => { e.stopPropagation(); if (e.altKey) closeOtherTabs(t.path); else closeTab(t.path); }}><Icon n="x" s={13} /></span>
          </div>
        ))}
      </div>
      {active && <div className="crumbs">{crumbs.map((c, i) => <span key={i} className={i === crumbs.length - 1 ? "last" : ""}>{i > 0 && <Icon n="chev" s={11} c="var(--fa)" />}{c}</span>)}</div>}
      <div className="cmhost" ref={host} style={{ display: active ? "block" : "none" }} />
      {!active && <div className="empty"><div><div className="big">No file open</div><div>Press <kbd>⇧</kbd> <kbd>⇧</kbd> to search, or pick a file in the tree</div></div></div>}
    </section>
  );
}
