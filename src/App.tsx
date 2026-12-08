import { CliView } from "./components/CliView";
import { useEffect } from "react";
import { useStore, wireClaude } from "./lib/store";
import { wireTerms } from "./lib/terms";
import { api } from "./lib/api";
import { createDoubleShift, lookup, normalize } from "./lib/keymap";
import { runAction, setClaude } from "./lib/actions";
import { TitleBar } from "./components/TitleBar";
import { FileTree } from "./components/FileTree";
import { EditorArea, langName } from "./components/EditorArea";
import { AskPopover } from "./components/AskPopover";
import { ClaudePanel } from "./components/ClaudePanel";
import { Review } from "./components/Review";
import { SearchEverywhere, Switcher, CommitDialog } from "./components/Overlays";
import { Icon, ClaudeMark } from "./components/ui";
import { TerminalPanel } from "./components/TerminalPanel";
import { Resizer } from "./components/Resizer";
import { RunPicker } from "./components/RunPicker";
import { Settings } from "./components/Settings";
import { useLsp, langInfo, statusKey } from "./lib/lsp";


export default function App() {
  const s = useStore();
  const p = s.projects.find((x) => x.id === s.activeId);

  useEffect(() => { // `tern .`, Finder "Open With", Dock drops: open the project (and file) and bring it to the front
    let off = () => {};
    const open = async (o: { root: string; file?: string }) => { const st = useStore.getState(); await st.addProject(o.root); if (o.file) await useStore.getState().openFile(o.file); };
    api.takePendingOpens().then(async (all) => { for (const o of all) await open(o); });
    api.onOpenPath((o) => { void api.takePendingOpens(); void open(o); }).then((u) => { off = u; });
    return () => off();
  }, []);
  useEffect(() => { // native macOS menu bar → the same actions as the shortcuts
    let off = () => {};
    api.onMenu(async (id) => {
      const st = useStore.getState();
      switch (id) {
        case "open_project": { const r = await api.pickFolder(); if (r) st.addProject(r); break; }
        case "switch_project": runAction("Tern.SwitchProject"); break;
        case "close_project": if (st.activeId) st.closeProject(st.activeId); break;
        case "settings": runAction("ShowSettings"); break;
        case "install_cli": api.installCli().then((p) => st.flash(`Installed: type  tern .  in any folder (${p})`)).catch((e) => st.flash(String(e))); break;
        case "save_all": runAction("SaveAll"); break;
        case "find_in_files": runAction("FindInPath"); break;
        case "new_session": runAction("Tern.NewSession"); break;
        case "new_worktree_session": runAction("Tern.NewWorktreeSession"); break;
        case "toggle_claude": runAction("Tern.ToggleClaude"); break;
        case "run": runAction("Tern.Run"); break;
      }
    }).then((u) => { off = u; });
    return () => off();
  }, []);
  useEffect(() => {
    wireClaude(); void wireTerms();
    useStore.getState().loadKeymap();
    if (s.activeId) s.setActive(s.activeId);
    const ds = createDoubleShift(() => runAction("SearchEverywhere"));
    const down = (e: KeyboardEvent) => {
      ds.down(e);
      const combo = normalize(e);
      if (!combo || !(e.metaKey || e.ctrlKey || e.altKey)) return;
      const a = lookup(useStore.getState().keymap, combo);
      if (a && runAction(a.id)) { e.preventDefault(); e.stopPropagation(); }
    };
    const up = (e: KeyboardEvent) => ds.up(e);
    window.addEventListener("keydown", down, true); window.addEventListener("keyup", up, true);
    return () => { window.removeEventListener("keydown", down, true); window.removeEventListener("keyup", up, true); };
  }, []);

  const lsp = useLsp();
  const li = p?.active ? langInfo(p.active) : undefined;
  const ls = p && li ? lsp[statusKey(p.root, li.group)] : undefined;
  const lspChip = li ? (
    <button className="si chipbtn" onClick={() => s.setOverlay("settings")} title="Language server">
      <i className={"ld " + (ls?.state ?? "idle")} />{li.label}{ls?.state === "missing" ? " · install" : ls?.state === "starting" ? " · starting" : ""}
    </button>) : null;
  const claudeFull = !!p && s.showClaude && s.center === "editor" && s.layout.claudeDock === "side" && (p.tabs.length === 0 || s.layout.claudeMax);
  const changed = p ? Object.keys(p.git).length : 0;
  const working = p ? p.sessions.filter((x) => x.status === "working").length : 0;
  const runList = Object.values(s.runs);
  const running = runList.filter((r) => r.status === "running").length, queued = runList.filter((r) => r.status === "queued").length;
  return (
    <div className="app">
      <AskPopover />
      <TitleBar />
      {!p ? (
        <div className="welcome"><div className="card">
          <img className="mark" src="/tern.svg" alt="" width={84} height={84} /><div className="logo">Tern</div><p>A light IDE with JetBrains keys and Claude Code built in.</p>
          <button className="primary big" onClick={async () => { const r = await api.pickFolder(); if (r) s.addProject(r); }}>Open a folder</button>
        </div></div>
      ) : (
        <div className="body">
          <nav className="rail" aria-label="Tool windows">
            <button className={s.showTree ? "active" : ""} aria-label="Project" onClick={() => runAction("ActivateProjectToolWindow")}><Icon n="folder" s={18} /></button>
            <button className={s.center === "review" ? "active" : ""} aria-label="Review changes" onClick={() => runAction("Tern.ReviewChanges")}><Icon n="diff" s={18} /></button>
            <button className={s.showClaude ? "active" : ""} aria-label="Claude" onClick={() => setClaude(!s.showClaude)}><ClaudeMark s={20} dim={!s.showClaude} /></button>
            <button className={"clirail" + (s.center === "cli" ? " active" : "")} aria-label="Claude CLI" title="Claude CLI: the real interactive claude, split, with Tern's input bar" onClick={() => s.setCenter(s.center === "cli" ? "editor" : "cli")}><ClaudeMark s={16} dim={s.center !== "cli"} /><i>›_</i></button>
            <button className={s.showTerm ? "active" : ""} aria-label="Terminal" onClick={() => runAction("ActivateTerminalToolWindow")}><Icon n="term" s={18} /></button>
          </nav>
          {s.showTree && s.center !== "review" && <><div style={{ width: s.layout.tree, flex: "none", display: "flex", minWidth: 0 }}><FileTree p={p} /></div><Resizer dir="x" onStart={() => s.layout.tree} onDrag={(v, d) => s.setLayout({ tree: Math.max(160, Math.min(520, v + d)) })} /></>}
          <div className="center">
            {s.center === "cli" ? <CliView p={p} /> : claudeFull ? <ClaudePanel p={p} /> : s.center === "review" ? <Review p={p} /> : <EditorArea p={p} />}
            {s.showTerm && p.terms.length > 0 && <>
              <Resizer dir="y" onStart={() => s.layout.term} onDrag={(v, d) => s.setLayout({ term: Math.max(100, Math.min(600, v - d)) })} />
              <div style={{ height: s.layout.term, flex: "none", display: "flex", minHeight: 0 }}><TerminalPanel p={p} /></div></>}
            {s.showClaude && s.layout.claudeDock === "bottom" && <>
              <Resizer dir="y" onStart={() => s.layout.claudeH} onDrag={(v, d) => s.setLayout({ claudeH: Math.max(160, Math.min(700, v - d)) })} />
              <div style={{ height: s.layout.claudeH, flex: "none", display: "flex", minHeight: 0 }}><ClaudePanel p={p} /></div></>}
          </div>
          {s.showClaude && !claudeFull && s.layout.claudeDock === "side" && <><Resizer dir="x" onStart={() => s.layout.claude} onDrag={(v, d) => s.setLayout({ claude: Math.max(300, Math.min(720, v - d)) })} /><div style={{ width: s.layout.claude, flex: "none", display: "flex", minWidth: 0 }}><ClaudePanel p={p} /></div></>}
        </div>
      )}
      <div className="status">
        {p?.branch && <span className="si"><Icon n="branch" s={13} />{p.branch}</span>}
        {p && <span className="si">{changed ? `${changed} changed` : "clean"}</span>}
        {working > 0 && <span className="si clay"><span className="pulse" />{working} Claude working</span>}
        {(running > 0 || queued > 0) && <button className="si chipbtn clay" aria-label="Running tasks" title="Show the task terminal" onClick={() => { useStore.setState({ showTerm: true }); const r = runList.find((x) => x.status === "running") ?? runList.find((x) => x.status === "queued"); const pr = r && s.projects.find((x) => x.id === r.projectId); if (r && pr) { s.setActive(pr.id).then(() => s.setTerm(r.id)); } }}><span className="pulse" />{running} running{queued > 0 ? ` · ${queued} queued` : ""}</button>}
        {s.mem && (running > 0 || queued > 0) && <span className={"si ram" + (s.mem.used_pct > 92 ? " hot" : s.mem.used_pct > 80 ? " warm" : "")} title={`System memory in use (${s.mem.total_gb.toFixed(0)} GB Mac)`}>RAM {s.mem.used_pct}%</span>}
        {lspChip}
        <span className="spacer" />
        {p?.active && <><span className="si">Ln {s.cursor.line}, Col {s.cursor.col}</span><span className="si">UTF-8</span><span className="si">{langName(p.active)}</span></>}
        {s.toast && <span className="si toast">{s.toast}</span>}
      </div>
      {s.overlay === "search" && p && <SearchEverywhere p={p} />}
      {s.overlay === "switcher" && <Switcher />}
      {s.overlay === "commit" && p && <CommitDialog p={p} />}
      {s.overlay === "settings" && <Settings />}
      {s.overlay === "run" && p && <RunPicker p={p} />}
    </div>
  );
}
