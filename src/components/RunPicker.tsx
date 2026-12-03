import { useEffect, useMemo, useRef, useState } from "react";
import { useStore, Project } from "../lib/store";
import { buildTasks, pickWebBuild, lowRamFor, missingTools, RunTask } from "../lib/tasks";
import { fuzzyFilter } from "../lib/fuzzy";
import { Icon } from "./ui";

const GROUP_ICON: Record<string, string> = { "Spring Boot": "play", Java: "play", Capacitor: "branch", Android: "play", iOS: "play", Scripts: "term" };

export function RunPicker({ p }: { p: Project }) {
  const { setOverlay, runTask, runInfo, refreshRun, settings, setWebBuild, flash } = useStore();
  const [q, setQ] = useState(""); const [sel, setSel] = useState(0);
  const input = useRef<HTMLInputElement>(null); const list = useRef<HTMLDivElement>(null);
  const data = runInfo[p.root];
  useEffect(() => { void refreshRun(); }, []);
  useEffect(() => { const ts = [0, 60, 200].map((d) => setTimeout(() => input.current?.focus(), d)); return () => ts.forEach(clearTimeout); }, []);

  const lowRam = lowRamFor(settings.buildMode, data?.tc.mem_gb ?? 0);
  const webBuild = p.webBuild ?? (data ? pickWebBuild(data.info.scripts) : undefined);
  const tasks = useMemo(() => (data ? buildTasks(data.info, { lowRam, webBuild }) : []), [data, lowRam, webBuild]);
  const shown = useMemo(() => (q.trim() ? fuzzyFilter(tasks, q, (t) => t.title + " " + t.cmd, 60) : tasks), [tasks, q]);
  useEffect(() => setSel(0), [q]);
  useEffect(() => { list.current?.querySelector(".mrow.sel")?.scrollIntoView({ block: "nearest" }); }, [sel]);
  const cur = shown[sel];
  const miss = cur ? missingTools(cur, data?.tc) : [];

  const run = (t?: RunTask) => {
    if (!t) return;
    const m = missingTools(t, data?.tc);
    if (m.length) { flash(`Needs ${m.map((x) => x.name).join(", ")} — see the hint below`); return; }
    setOverlay(null); runTask(t);
  };
  // Keyboard works whether or not the input has focus (same approach as the resume picker).
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === "ArrowDown") { e.preventDefault(); e.stopPropagation(); setSel((s) => Math.min(shown.length - 1, s + 1)); }
      else if (e.key === "ArrowUp") { e.preventDefault(); e.stopPropagation(); setSel((s) => Math.max(0, s - 1)); }
      else if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); run(shown[sel]); }
      else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); setOverlay(null); }
      else if (document.activeElement !== input.current && (e.key.length === 1 || e.key === "Backspace")) input.current?.focus();
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  });

  const rows: ({ head: string } | { t: RunTask; i: number })[] = [];
  let last = "";
  shown.forEach((t, i) => { if (!q.trim() && t.group !== last) { rows.push({ head: t.group }); last = t.group; } rows.push({ t, i }); });
  const scripts = data?.info.scripts ?? [];
  return (
    <div className="scrim" onMouseDown={() => setOverlay(null)}>
      <div className="modal" role="dialog" aria-label="Run" onMouseDown={(e) => e.stopPropagation()} style={{ width: 720 }}>
        <div className="mhead"><Icon n="play" s={17} c="var(--green)" />
          <input ref={input} value={q} onChange={(e) => setQ(e.target.value)} placeholder="Run a script, sync Capacitor, build an APK…" aria-label="Run task" /><kbd>esc</kbd></div>
        {data && <div className="tchips" aria-label="Toolchain">
          {data.tc.tools.filter((t) => t.name !== "adb" && (t.name !== "CocoaPods" || data.info.capacitor?.ios === "workspace") && (data.info.capacitor || t.name === "")).map((t) => (
            <span key={t.name} className={"tchip " + (t.ok ? "ok" : "bad")} title={t.ok ? t.path : t.fix}><i />{t.name}</span>))}
          {data.info.capacitor && <span className="tchip mode" title="Memory mode, change in Settings">{lowRam ? "Low-RAM builds" : "Fast builds"} · {Math.round(data.tc.mem_gb)} GB</span>}
          <span className="spacer" /><span className="tchip pm">{data.info.pm}{data.info.vue ? " · Vue" : ""}</span>
        </div>}
        <div className="mlist rlist" role="listbox" ref={list}>
          {!data && <div className="mempty">Looking at the project…</div>}
          {data && shown.length === 0 && <div className="mempty">{tasks.length ? "No matching tasks" : "No package.json scripts or Capacitor project found here"}</div>}
          {rows.map((r) => "head" in r ? <div key={"h" + r.head} className="rgroup">{r.head}</div> : (
            <div key={r.t.id} role="option" aria-selected={r.i === sel} className={"mrow tall" + (r.i === sel ? " sel" : "")} onMouseMove={() => setSel(r.i)} onClick={() => run(r.t)}>
              <span className={"ravatar run-" + r.t.group.toLowerCase()}><Icon n={GROUP_ICON[r.t.group]} s={13} /></span>
              <div className="grow"><div className="rtitle">{r.t.title}</div><div className="rmeta mono">{r.t.steps ? "web build + sync, then Gradle and Xcode one after the other" : r.t.cmd.length > 110 ? r.t.cmd.slice(0, 110) + "…" : r.t.cmd}</div></div>
              {missingTools(r.t, data?.tc).length > 0 ? <span className="rtime warn">needs {missingTools(r.t, data?.tc)[0].name}</span> : r.t.heavy ? <span className="rtime">heavy</span> : null}
            </div>
          ))}
        </div>
        {miss.length > 0 && <div className="mhint">{miss.map((m) => <div key={m.name}><b>{m.name} not found.</b> {m.fix}</div>)}</div>}
        <div className="mfoot"><span><kbd>↑↓</kbd> navigate</span><span><kbd>⏎</kbd> run</span><span className="spacer" />
          {data?.info.capacitor && scripts.length > 0 && <label className="incl">Web build script
            <select aria-label="Web build script" value={webBuild ?? ""} onChange={(e) => setWebBuild(e.target.value)}>
              {scripts.map((s) => <option key={s.name} value={s.name}>{s.name}</option>)}
            </select></label>}
        </div>
      </div>
    </div>
  );
}
