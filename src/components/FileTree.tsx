import { useEffect, useRef } from "react";
import { useStore, Project } from "../lib/store";
import { Badge, Icon } from "./ui";

const GIT_COLOR: Record<string, string> = { M: "var(--amber)", A: "var(--green)", "?": "var(--green)", D: "var(--red)", R: "var(--blue)" };

function Rows({ p, dir, depth }: { p: Project; dir: string; depth: number }) {
  const { toggleDir, openFile, selectDir } = useStore();
  return (
    <>
      {(p.dirs[dir] ?? []).map((e) => {
        const open = !!p.expanded[e.path];
        const g = p.git[e.path];
        const dirty = e.is_dir && Object.keys(p.git).some((k) => k.startsWith(e.path + "/"));
        return (
          <div key={e.path}>
            <div className={"trow" + (p.active === e.path ? " active" : "") + (p.selDir === e.path ? " sel" : "")} style={{ paddingLeft: 10 + depth * 16 }}
              onClick={() => { selectDir(e.is_dir ? e.path : undefined); if (e.is_dir) toggleDir(e.path); else openFile(e.path); }} role="treeitem" aria-expanded={e.is_dir ? open : undefined}>
              {e.is_dir ? <Icon n={open ? "chevd" : "chev"} s={13} c="var(--fa)" /> : <span style={{ width: 13 }} />}
              {e.is_dir ? <Icon n="folder" c={open ? "#7f8cff" : "var(--mu)"} /> : <Badge path={e.path} />}
              <span className="name" style={{ color: g ? GIT_COLOR[g] : undefined }}>{e.name}</span>
              {p.touched.includes(e.path) && <span className="cdot" title="Edited by Claude" />}
              {g && <span className="gcode" style={{ color: GIT_COLOR[g] }}>{g === "?" ? "U" : g}</span>}
              {dirty && !open && <span className="cdot" style={{ background: "var(--amber)" }} />}
            </div>
            {e.is_dir && open && <Rows p={p} dir={e.path} depth={depth + 1} />}
          </div>
        );
      })}
    </>
  );
}
export function FileTree({ p }: { p: Project }) {
  const reveal = useStore((s) => s.reveal);
  const body = useRef<HTMLDivElement>(null);
  // Always select the opened file in the tree: expand its folders, then scroll its row into view.
  useEffect(() => {
    if (!p.active) return;
    let live = true;
    reveal(p.active).then(() => setTimeout(() => { if (live) body.current?.querySelector(".trow.active")?.scrollIntoView({ block: "nearest" }); }, 40));
    return () => { live = false; };
  }, [p.active, p.id, reveal]);
  return (
    <section className="island tree">
      <header><span className="dot" style={{ background: p.color }} />{p.name}<span className="spacer" />{p.branch && <span className="branch"><Icon n="branch" s={12} />{p.branch}</span>}</header>
      <div className="treebody" role="tree" ref={body} tabIndex={-1}><Rows p={p} dir={p.root} depth={0} /></div>
    </section>
  );
}
