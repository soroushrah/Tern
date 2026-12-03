import { useStore } from "../lib/store";
import { api } from "../lib/api";
import { Icon, Kbd } from "./ui";

export function TitleBar() {
  const { projects, activeId, setActive, addProject, closeProject, setOverlay } = useStore();
  return (
    <div className="titlebar" data-tauri-drag-region>
      <div className="projects">
        {projects.map((p) => {
          const working = p.sessions.filter((s) => s.status === "working").length;
          const attn = p.sessions.filter((s) => s.unread).length;
          return (
            <button key={p.id} className={"ptab" + (p.id === activeId ? " active" : "")} onClick={() => setActive(p.id)}>
              <span className="dot" style={{ background: p.color }} />
              {p.name}
              {working > 0 && <span className="pulse" title={`${working} Claude session(s) working`} />}
              {attn > 0 && <span className="count" title="Sessions finished">{attn}</span>}
              {p.id === activeId && projects.length > 0 && (
                <span role="button" aria-label={`Close ${p.name}`} className="x" onClick={(e) => { e.stopPropagation(); closeProject(p.id); }}><Icon n="x" s={12} /></span>
              )}
            </button>
          );
        })}
        <button className="iconbtn" aria-label="Open folder" onClick={async () => { const r = await api.pickFolder(); if (r) addProject(r); }}><Icon n="plus" /></button>
      </div>
      <div className="spacer" data-tauri-drag-region />
      <button className="iconbtn runbtn" aria-label="Run tasks" title="Run tasks (⌃R)" onClick={() => setOverlay("run")}><Icon n="play" s={15} c="var(--green)" /></button>
      <button className="searchpill" onClick={() => setOverlay("search")}><Icon n="search" s={15} /><span>Search everywhere</span><Kbd k="shift shift" /></button>
    </div>
  );
}
