import { useState } from "react";
import { useStore, docs, viewRef, buildState } from "../lib/store";
import { useLsp, statusKey, resetStatus, resetGroup } from "../lib/lsp";
import { api } from "../lib/api";
import { label } from "../lib/keymap";
import { Icon } from "./ui";

const SERVERS = [
  { group: "php", lang: "php", name: "PHP · Intelephense" },
  { group: "ts", lang: "ts", name: "TypeScript / JavaScript" },
  { group: "py", lang: "py", name: "Python · Pyright" },
  { group: "rs", lang: "rs", name: "Rust · rust-analyzer" },
];
const MODES: [string, string][] = [["manual", "Ask every time: every edit and command needs your OK"], ["acceptEdits", "Auto-edit: Claude edits files freely"], ["auto", "Auto: Claude decides what is safe to run itself and only asks for risky things"], ["plan", "Plan: Claude only proposes, never edits"], ["bypassPermissions", "Skip permissions (--dangerously-skip-permissions): no permission checks (use with care)"]];

export function Settings() {
  const { settings, setSettings, setProjectEnv, setOverlay, keymap, keymapSource, activeId, projects, flash } = useStore();
  const p = projects.find((x) => x.id === activeId);
  const lsp = useLsp();
  const [busy, setBusy] = useState<string>();
  const [filter, setFilter] = useState("");

  const install = async (lang: string, group: string) => {
    if (!p) return;
    setBusy(group); flash("Installing language server…");
    try {
      await api.lspInstall(lang);
      resetStatus(p.root, group);
      for (const root of resetGroup(group)) { // other projects that were waiting for this shared server
        const q = useStore.getState().projects.find((x) => x.root === root);
        if (q && q.id !== p.id) for (const t of q.tabs) { const old = docs.get(t.path); if (old) docs.set(t.path, await buildState(q.root, t.path, old.doc.toString(), old.selection.main.head)); }
      }
      for (const t of p.tabs) { const old = docs.get(t.path); if (old) docs.set(t.path, await buildState(p.root, t.path, old.doc.toString(), old.selection.main.head)); }
      const a = p.active ? docs.get(p.active) : undefined; if (a) viewRef.view?.setState(a);
      flash("Installed");
    } catch (e) { flash("Install failed: " + String(e).slice(0, 100)); }
    setBusy(undefined);
  };
  const shown = keymap.filter((a) => a.keys.length && a.title.toLowerCase().includes(filter.toLowerCase()));
  return (
    <div className="scrim" onMouseDown={() => setOverlay(null)}>
      <div className="modal settings" role="dialog" aria-label="Settings" onMouseDown={(e) => e.stopPropagation()} onKeyDown={(e) => e.key === "Escape" && setOverlay(null)} style={{ width: 760 }}>
        <div className="mhead"><span className="mtitle">Settings</span><button className="iconbtn" aria-label="Close settings" onClick={() => setOverlay(null)}><Icon n="x" /></button></div>
        <div className="sbody">
          <h3>Appearance</h3>
          <div className="srow"><span>Theme</span><div className="seg">{(["dark", "light"] as const).map((t) => <button key={t} className={settings.theme === t ? "on" : ""} onClick={() => setSettings({ theme: t })}>{t === "dark" ? "Dark" : "Light"}</button>)}</div></div>
          <div className="srow"><span>Auto-save <small className="hint">Write changes to disk as you type, when switching away and before sending to Claude</small></span><div className="seg">{[true, false].map((v) => <button key={String(v)} aria-label={`Auto-save ${v ? "on" : "off"}`} className={settings.autoSave === v ? "on" : ""} onClick={() => { setSettings({ autoSave: v }); if (v) void useStore.getState().flushSaves(); }}>{v ? "On" : "Off"}</button>)}</div></div>
          <div className="srow"><span>Copy on select <small className="hint">Claude chat &amp; terminal, like the Claude Code CLI</small></span><div className="seg">{[true, false].map((v) => <button key={String(v)} aria-label={`Copy on select ${v ? "on" : "off"}`} className={settings.copyOnSelect === v ? "on" : ""} onClick={() => setSettings({ copyOnSelect: v })}>{v ? "On" : "Off"}</button>)}</div></div>
          <div className="srow"><span>Editor font size</span><div className="seg"><button aria-label="Smaller" onClick={() => setSettings({ fontSize: Math.max(10, settings.fontSize - 1) })}>−</button><span className="val">{settings.fontSize}px</span><button aria-label="Larger" onClick={() => setSettings({ fontSize: Math.min(24, settings.fontSize + 1) })}>+</button></div></div>
          <h3>Editor</h3>
          <div className="srow"><span>Build memory <small className="hint">Gradle and Xcode without the IDE. Auto = low-RAM on Macs under 12 GB (single-use JVM, capped heap, 2 workers)</small></span><div className="seg">{([["auto", "Auto"], ["low", "Low RAM"], ["fast", "Fast"]] as const).map(([v, l]) => <button key={v} aria-label={`Build memory ${l}`} className={settings.buildMode === v ? "on" : ""} onClick={() => setSettings({ buildMode: v })}>{l}</button>)}</div></div>
          <div className="srow"><span>Parallel builds <small className="hint">Android and iOS at the same time. Auto = only on Macs with 16 GB or more; otherwise they queue</small></span><div className="seg">{([["auto", "Auto"], ["on", "On"], ["off", "Off"]] as const).map(([v, l]) => <button key={v} aria-label={`Parallel builds ${l}`} className={settings.parallelBuilds === v ? "on" : ""} onClick={() => setSettings({ parallelBuilds: v })}>{l}</button>)}</div></div>
          <div className="srow"><span>JDK path <small className="hint">All projects. Empty = auto-detect (JAVA_HOME, Homebrew, Android Studio's bundled JDK)</small></span><input className="sfield" aria-label="JDK path" placeholder="auto-detected" value={settings.javaHome} onChange={(e) => setSettings({ javaHome: e.target.value })} /></div>
          <div className="srow"><span>Android SDK path <small className="hint">All projects. Empty = auto-detect (ANDROID_HOME, android/local.properties, ~/Library/Android/sdk)</small></span><input className="sfield" aria-label="Android SDK path" placeholder="auto-detected" value={settings.androidHome} onChange={(e) => setSettings({ androidHome: e.target.value })} /></div>
          {p && <>
            <div className="srow"><span>JDK path · {p.name} <small className="hint">Only this project (e.g. it needs JDK 17 while others use 21). Empty = use the setting above</small></span><input className="sfield" aria-label="JDK path for this project" placeholder={settings.javaHome || "same as all projects"} value={p.javaHome ?? ""} onChange={(e) => setProjectEnv(p.id, { javaHome: e.target.value })} /></div>
            <div className="srow"><span>Android SDK path · {p.name} <small className="hint">Only this project. Empty = use the setting above</small></span><input className="sfield" aria-label="Android SDK path for this project" placeholder={settings.androidHome || "same as all projects"} value={p.androidHome ?? ""} onChange={(e) => setProjectEnv(p.id, { androidHome: e.target.value })} /></div>
          </>}
          <label className="srow"><span>Reformat on save <em>(Pint, Prettier, ruff/black, rustfmt when found in the project)</em></span><input type="checkbox" checked={settings.formatOnSave} onChange={(e) => setSettings({ formatOnSave: e.target.checked })} /></label>
          <h3>Reading</h3>
          <div className="srow"><span>Interface size <small className="hint">scales the whole IDE</small></span>
            <div className="seg">{[[0.95, "Small"], [1.1, "Comfortable"], [1.25, "Large"], [1.4, "Extra large"]].map(([v, l]) => <button key={String(v)} aria-label={`Interface ${l}`} className={Math.abs(settings.uiZoom - (v as number)) < 0.02 ? "on" : ""} onClick={() => setSettings({ uiZoom: v as number })}>{l}</button>)}</div></div>
          <div className="srow"><span>Code size <small className="hint">editor and terminal</small></span>
            <input type="number" min={11} max={24} aria-label="Code font size" value={settings.fontSize} onChange={(e) => setSettings({ fontSize: Math.max(11, Math.min(24, Number(e.target.value) || 14)) })} style={{ width: 60 }} /></div>
          <div className="srow"><span>Chat text size</span>
            <input type="number" min={12} max={22} aria-label="Chat font size" value={settings.chatSize} onChange={(e) => setSettings({ chatSize: Math.max(12, Math.min(22, Number(e.target.value) || 14)) })} style={{ width: 60 }} /></div>
          <div className="srow"><span>Chat font</span>
            <div className="seg">{[["sans", "Sans"], ["serif", "Serif"], ["mono", "Mono"]].map(([v, l]) => <button key={v} aria-label={`Chat font ${l}`} className={settings.chatFont === v ? "on" : ""} onClick={() => setSettings({ chatFont: v as "sans" })}>{l}</button>)}</div></div>
          <h3>Claude</h3>
          <div className="srow"><span>Live streaming <small className="hint">CLI engine: show Claude's words, thinking and commands as they are written (a local proxy reads the CLI's answer stream; nothing is changed). Restart a session to apply.</small></span>
            <input type="checkbox" aria-label="Live streaming" checked={settings.cliLive !== false} onChange={(e) => setSettings({ cliLive: e.target.checked })} /></div>
          <div className="srow"><span>Engine <small className="hint">for new sessions · switch any session with its Stream / CLI chip</small></span>
            <div className="seg">{([["cli", "CLI (real interactive claude)"], ["stream", "Stream (claude -p)"]] as const).map(([v, l]) => <button key={v} aria-label={`Engine ${v}`} className={(settings.claudeEngine ?? "cli") === v ? "on" : ""} onClick={() => setSettings({ claudeEngine: v })}>{l}</button>)}</div></div>
          <div className="srow"><span>Default permission mode for new sessions</span>
            <select aria-label="Default Claude mode" value={settings.claudeMode} onChange={(e) => { if (e.target.value === "bypassPermissions" && !confirm("Skip permissions starts Claude with --dangerously-skip-permissions: it runs any command and edits any file without asking. Continue?")) return; setSettings({ claudeMode: e.target.value }); }}>
              {MODES.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
            </select></div>
          <div className="srow"><span>Model <small className="hint">for new sessions</small></span>
            <select aria-label="Default Claude model" value={settings.model} onChange={(e) => setSettings({ model: e.target.value })}>
              {[["", "Claude Code default"], ["opus", "Opus"], ["sonnet", "Sonnet"], ["haiku", "Haiku"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></div>
          <div className="srow"><span>Effort <small className="hint">how hard Claude thinks</small></span>
            <select aria-label="Default Claude effort" value={settings.effort} onChange={(e) => setSettings({ effort: e.target.value })}>
              {[["", "Default"], ["low", "Low"], ["medium", "Medium"], ["high", "High"], ["xhigh", "Extra high"], ["max", "Max"]].map(([v, l]) => <option key={v} value={v}>{l}</option>)}</select></div>
          <div className="srow"><span>Keep Claude warm <small className="hint">minutes an idle session keeps its process (RAM); it resumes instantly after</small></span>
            <input type="number" min={1} max={60} aria-label="Keep warm minutes" value={settings.keepWarmMin} onChange={(e) => setSettings({ keepWarmMin: Math.max(1, Math.min(60, Number(e.target.value) || 4)) })} style={{ width: 60 }} /></div>
          <label className="srow"><span>Show thinking live <small className="hint">expand Claude's reasoning while it streams</small></span><input type="checkbox" aria-label="Show thinking" checked={settings.showThinking} onChange={(e) => setSettings({ showThinking: e.target.checked })} /></label>
          <label className="srow"><span>Suggest next prompts <small className="hint">grey text in the box after each reply; → or Tab uses it (one small extra model call per reply)</small></span><input type="checkbox" aria-label="Suggest prompts" checked={settings.suggestPrompts} onChange={(e) => setSettings({ suggestPrompts: e.target.checked })} /></label>
          <h3>Language servers {p && <em>· {p.name}</em>}</h3>
          {SERVERS.map((s) => {
            const st = p ? lsp[statusKey(p.root, s.group)] : undefined;
            const state = st?.state ?? "idle";
            return (
              <div className="srow" key={s.group}><span>{s.name}</span>
                <span className="lsp"><i className={"ld " + state} />{state === "idle" ? "starts when you open a file" : state === "missing" ? "not installed" : state}</span>
                {(state === "missing" || state === "error") && <button className="primary" disabled={busy === s.group} onClick={() => install(s.lang, s.group)}>{busy === s.group ? "Installing…" : "Install"}</button>}
              </div>);
          })}
          <h3>Keymap <em>· {keymapSource}</em></h3>
          <input className="sfilter" aria-label="Filter shortcuts" placeholder="Filter shortcuts…" value={filter} onChange={(e) => setFilter(e.target.value)} />
          <div className="keys">{shown.map((a) => <div key={a.id} className="krow"><span>{a.title}</span><span>{a.keys.map((k) => <kbd key={k}>{label(k)}</kbd>)}</span></div>)}</div>
        </div>
      </div>
    </div>
  );
}
