import { useCallback, useEffect, useState } from "react";
import { useStore, Session, Project, cwdOf, ctl } from "../lib/store";
import { api } from "../lib/api";
import { collectAgents, fmtK } from "./chat";
import { Rich } from "./Markdown";

type Scope = "user" | "project" | "local";
type Json = Record<string, any>;
const SCOPES: [Scope, string, string][] = [["user", "All projects", "~/.claude/settings.json"], ["project", "This project (shared)", ".claude/settings.json"], ["local", "This project (just me)", ".claude/settings.local.json"]];
const settingsPath = async (scope: Scope, root: string) => scope === "user" ? (await api.homeDir()) + "/.claude/settings.json" : scope === "project" ? root + "/.claude/settings.json" : root + "/.claude/settings.local.json";

/** One of Claude Code's settings.json files, read and written in place. Everything is kept; only the edited key changes. */
function useSettingsFile(root: string, scope: Scope) {
  const [obj, setObj] = useState<Json>({}); const [path, setPath] = useState(""); const [err, setErr] = useState(""); const [raw, setRaw] = useState("{}");
  const { flash } = useStore();
  useEffect(() => { (async () => {
    const f = await settingsPath(scope, root); setPath(f);
    const t = await api.readFile(f).catch(() => "");
    try { const o = t.trim() ? JSON.parse(t) : {}; setObj(o); setRaw(JSON.stringify(o, null, 2)); setErr(""); } catch (e) { setObj({}); setRaw(t); setErr("This file is not valid JSON: " + String((e as Error).message).slice(0, 80)); }
  })(); }, [root, scope]);
  const write = useCallback(async (o: Json) => { await api.writeFile(path, JSON.stringify(o, null, 2) + "\n"); setObj(o); setRaw(JSON.stringify(o, null, 2)); setErr(""); }, [path]);
  const update = (f: (o: Json) => Json) => { if (err) return flash("Fix the JSON first (Raw tab)"); write(f(structuredClone(obj))).catch((e) => flash(String(e).slice(0, 100))); };
  return { obj, path, err, raw, setRaw, update, write };
}
const ScopeTabs = ({ scope, set }: { scope: Scope; set: (s: Scope) => void }) => <div className="segs" role="tablist" aria-label="Settings level">{SCOPES.map(([v, l]) => <button key={v} role="tab" aria-selected={scope === v} className={"seg" + (scope === v ? " on" : "")} onClick={() => set(v)}>{l}</button>)}</div>;
const unset = (o: Json, k: string, v: unknown) => { if (v === "" || v === undefined || v === null) delete o[k]; else o[k] = v; return o; };

export function ConfigScreen({ p }: { p: Project }) {
  const [scope, setScope] = useState<Scope>("user"); const [tab, setTab] = useState<"form" | "raw">("form");
  const f = useSettingsFile(p.root, scope); const o = f.obj;
  const toggle = (k: string, label: string, hint: string) => <label className="crow3"><span>{label}<small>{hint}</small></span><input type="checkbox" aria-label={label} checked={!!o[k]} onChange={(e) => f.update((x) => unset(x, k, e.target.checked || undefined))} /></label>;
  const [envK, setEnvK] = useState(""); const [envV, setEnvV] = useState("");
  return <>
    <ScopeTabs scope={scope} set={setScope} />
    <div className="small">{f.path}</div>
    {f.err && <div className="rerr">{f.err}</div>}
    <div className="segs"><button className={"seg" + (tab === "form" ? " on" : "")} onClick={() => setTab("form")}>Options</button><button className={"seg" + (tab === "raw" ? " on" : "")} onClick={() => setTab("raw")}>Raw JSON</button></div>
    {tab === "form" ? <>
      <label className="crow3"><span>Model<small>alias or full id, e.g. opus, claude-sonnet-5-5</small></span><input aria-label="Model" defaultValue={o.model ?? ""} key={scope + (o.model ?? "")} onBlur={(e) => f.update((x) => unset(x, "model", e.target.value.trim()))} /></label>
      <label className="crow3"><span>Output style<small>how Claude writes (Default, Explanatory, Learning, or yours)</small></span><input aria-label="Output style" defaultValue={o.outputStyle ?? ""} key={"o" + scope + (o.outputStyle ?? "")} onBlur={(e) => f.update((x) => unset(x, "outputStyle", e.target.value.trim()))} /></label>
      <label className="crow3"><span>Default permission mode</span><select aria-label="Default permission mode" value={o.permissions?.defaultMode ?? ""} onChange={(e) => f.update((x) => { x.permissions = x.permissions ?? {}; unset(x.permissions, "defaultMode", e.target.value); return x; })}><option value="">Claude Code default</option><option value="default">Ask each time</option><option value="acceptEdits">Auto-edit</option><option value="auto">Auto (Claude decides)</option><option value="plan">Plan</option><option value="bypassPermissions">Full access</option></select></label>
      {toggle("alwaysThinkingEnabled", "Always think", "extended thinking on every turn")}
      {toggle("includeCoAuthoredBy", "Co-author commits", "add “Co-Authored-By: Claude” to commits")}
      {toggle("verbose", "Verbose output", "show full tool output")}
      <label className="crow3"><span>Keep history for<small>days before old conversations are deleted</small></span><input type="number" min={1} aria-label="Cleanup days" style={{ width: 70 }} defaultValue={o.cleanupPeriodDays ?? ""} key={"c" + scope + (o.cleanupPeriodDays ?? "")} onBlur={(e) => f.update((x) => unset(x, "cleanupPeriodDays", e.target.value ? Number(e.target.value) : ""))} /></label>
      <div className="small" style={{ marginTop: 6 }}>Environment variables for Claude</div>
      {Object.entries(o.env ?? {}).map(([k, v]) => <div key={k} className="srow"><span className="sk">{k}</span><span className="sv">{String(v)} <button className="chip" aria-label={`Remove ${k}`} onClick={() => f.update((x) => { delete x.env[k]; if (!Object.keys(x.env).length) delete x.env; return x; })}>✕</button></span></div>)}
      <div className="crow2"><input aria-label="Variable name" placeholder="NAME" value={envK} onChange={(e) => setEnvK(e.target.value)} /><input aria-label="Variable value" placeholder="value" value={envV} onChange={(e) => setEnvV(e.target.value)} /><button className="chip" disabled={!envK.trim()} onClick={() => { f.update((x) => { x.env = { ...(x.env ?? {}), [envK.trim()]: envV }; return x; }); setEnvK(""); setEnvV(""); }}>Add</button></div>
    </> : <>
      <textarea className="rawjson" aria-label="Raw settings JSON" value={f.raw} onChange={(e) => f.setRaw(e.target.value)} />
      <div className="cacts"><button className="primary" onClick={() => { try { f.write(JSON.parse(f.raw || "{}")); } catch (e) { useStore.getState().flash("Invalid JSON: " + String((e as Error).message).slice(0, 80)); } }}>Save</button></div>
    </>}
  </>;
}

export function PermissionsScreen({ p }: { p: Project }) {
  const [scope, setScope] = useState<Scope>("local"); const f = useSettingsFile(p.root, scope);
  const [add, setAdd] = useState<Record<string, string>>({});
  const rules = (k: "allow" | "ask" | "deny"): string[] => f.obj.permissions?.[k] ?? [];
  const set = (k: "allow" | "ask" | "deny", fn: (l: string[]) => string[]) => f.update((x) => { x.permissions = x.permissions ?? {}; const n = fn(x.permissions[k] ?? []); if (n.length) x.permissions[k] = n; else delete x.permissions[k]; return x; });
  const TITLES: Record<string, string> = { allow: "Always allow — runs without asking", ask: "Always ask", deny: "Never allow" };
  return <>
    <ScopeTabs scope={scope} set={setScope} /><div className="small">{f.path}</div>
    {f.err && <div className="rerr">{f.err}</div>}
    {(["allow", "ask", "deny"] as const).map((k) => <div key={k} className="rules">
      <div className="small"><b>{TITLES[k]}</b></div>
      {rules(k).map((r) => <div key={r} className="srow"><code className="sk">{r}</code><button className="chip" aria-label={`Remove ${r}`} onClick={() => set(k, (l) => l.filter((x) => x !== r))}>✕</button></div>)}
      {rules(k).length === 0 && <div className="small">None</div>}
      <div className="crow2"><input aria-label={`Add ${k} rule`} placeholder='e.g. Bash(npm run test:*)  ·  Edit(src/**)  ·  WebFetch(domain:github.com)' value={add[k] ?? ""} onChange={(e) => setAdd({ ...add, [k]: e.target.value })} onKeyDown={(e) => { if (e.key === "Enter" && (add[k] ?? "").trim()) { set(k, (l) => [...l, add[k].trim()]); setAdd({ ...add, [k]: "" }); } }} /><button className="chip" disabled={!(add[k] ?? "").trim()} onClick={() => { set(k, (l) => [...l, add[k].trim()]); setAdd({ ...add, [k]: "" }); }}>Add</button></div>
    </div>)}
  </>;
}

const EVENTS = ["PreToolUse", "PostToolUse", "UserPromptSubmit", "Stop", "SubagentStop", "SessionStart", "SessionEnd", "Notification", "PreCompact"];
export function HooksScreen({ p }: { p: Project }) {
  const [scope, setScope] = useState<Scope>("project"); const f = useSettingsFile(p.root, scope);
  const [ev, setEv] = useState("PostToolUse"); const [matcher, setMatcher] = useState(""); const [cmd, setCmd] = useState("");
  const hooks: Record<string, { matcher?: string; hooks: { type: string; command: string }[] }[]> = f.obj.hooks ?? {};
  const add = () => f.update((x) => { x.hooks = x.hooks ?? {}; (x.hooks[ev] = x.hooks[ev] ?? []).push({ ...(matcher.trim() ? { matcher: matcher.trim() } : {}), hooks: [{ type: "command", command: cmd.trim() }] }); return x; });
  const del = (e: string, i: number) => f.update((x) => { x.hooks[e].splice(i, 1); if (!x.hooks[e].length) delete x.hooks[e]; if (!Object.keys(x.hooks).length) delete x.hooks; return x; });
  const n = Object.values(hooks).reduce((a, l) => a + l.length, 0);
  return <>
    <ScopeTabs scope={scope} set={setScope} /><div className="small">{f.path}</div>
    {f.err && <div className="rerr">{f.err}</div>}
    <div className="small">Hooks run your commands at points in Claude's loop — format after every edit, block risky commands, notify when done.</div>
    {n === 0 && <div className="small">No hooks at this level.</div>}
    {Object.entries(hooks).map(([e, l]) => l.map((h, i) => <div key={e + i} className="hookrow"><span className="atype">{e}</span>{h.matcher && <code>{h.matcher}</code>}<code className="hcmd">{h.hooks.map((x) => x.command).join(" && ")}</code><button className="chip" aria-label={`Remove ${e} hook`} onClick={() => del(e, i)}>✕</button></div>))}
    <div className="small" style={{ marginTop: 6 }}><b>Add a hook</b></div>
    <div className="crow2"><select aria-label="Hook event" value={ev} onChange={(e) => setEv(e.target.value)}>{EVENTS.map((x) => <option key={x}>{x}</option>)}</select><input aria-label="Tool matcher" placeholder="Matcher (e.g. Edit|Write) — optional" value={matcher} onChange={(e) => setMatcher(e.target.value)} /></div>
    <div className="crow2"><input aria-label="Hook command" placeholder="Shell command, e.g. npx prettier --write $CLAUDE_FILE_PATHS" value={cmd} onChange={(e) => setCmd(e.target.value)} /><button className="chip" disabled={!cmd.trim()} onClick={() => { add(); setCmd(""); }}>Add</button></div>
  </>;
}

type Check = { name: string; ok: boolean | null; detail: string; fix?: string };
export function DoctorScreen({ p, s }: { p: Project; s: Session }) {
  const [rows, setRows] = useState<Check[]>([]); const [busy, setBusy] = useState(false);
  const run = useCallback(async () => {
    setBusy(true); const out: Check[] = []; const cwd = cwdOf(p, s);
    const sh = async (c: string) => (await api.shellExec(cwd, c).catch((e) => "ERR " + e)).trim();
    const v = await sh("claude --version 2>&1 | head -1"); out.push({ name: "Claude Code", ok: /\d+\.\d+/.test(v), detail: v || "not found", fix: "Install: npm i -g @anthropic-ai/claude-code" });
    const au = await sh("claude auth status 2>&1 | head -4"); out.push({ name: "Signed in", ok: !/not logged|not signed|error|ERR/i.test(au) && au.length > 0, detail: au.replace(/\n/g, " · ").slice(0, 160), fix: "Run /login" });
    for (const [n, c] of [["git", "git --version"], ["node", "node --version"], ["ripgrep", "rg --version | head -1"]] as const) { const r = await sh(c + " 2>&1"); out.push({ name: n, ok: /\d/.test(r), detail: r.split("\n")[0].slice(0, 80), fix: n === "ripgrep" ? "brew install ripgrep (faster search)" : undefined }); }
    for (const [sc, l] of SCOPES) { const f = await settingsPath(sc, p.root); const t = await api.readFile(f).catch(() => null); let ok: boolean | null = true; let d = t === null ? "not present (fine)" : "valid"; if (t !== null && t.trim()) { try { JSON.parse(t); } catch (e) { ok = false; d = "invalid JSON: " + String((e as Error).message).slice(0, 60); } } out.push({ name: `Settings · ${l}`, ok, detail: d }); }
    (s.info?.mcp ?? []).forEach((m) => out.push({ name: `MCP · ${m.name}`, ok: m.status === "connected", detail: m.status, fix: m.status === "connected" ? undefined : "Check the server command in your MCP config, then /reload-plugins" }));
    const mem = await api.sysMemory().catch(() => null); if (mem) out.push({ name: "Memory", ok: mem.used_pct < 90, detail: `${mem.used_pct.toFixed(0)}% of ${mem.total_gb} GB in use`, fix: "Close other apps or lower “keep Claude warm”" });
    setRows(out); setBusy(false);
  }, [p, s]);
  useEffect(() => { void run(); }, [run]);
  return <>
    {rows.map((r) => <div key={r.name} className="drow"><span className={"adot " + (r.ok ? "done" : "failed")} /><span className="dn">{r.name}</span><span className="dd">{r.detail}{!r.ok && r.fix && <em> — {r.fix}</em>}</span></div>)}
    <div className="cacts"><button className="primary" disabled={busy} onClick={run}>{busy ? "Checking…" : "Check again"}</button></div>
  </>;
}

export function AccountScreen({ p, s }: { p: Project; s: Session }) {
  const [st, setSt] = useState("Checking…"); const [busy, setBusy] = useState(false); const cwd = cwdOf(p, s);
  const refresh = useCallback(() => api.shellExec(cwd, "claude auth status 2>&1").then((t) => setSt(t.trim() || "No status")).catch((e) => setSt("Error: " + e)), [cwd]);
  useEffect(() => { void refresh(); }, [refresh]);
  const act = async (c: string) => { setBusy(true); setSt(c.includes("login") ? "Opening your browser to sign in…" : "Working…"); await api.shellExec(cwd, c).catch(() => ""); await refresh(); setBusy(false); useStore.getState().restartSession(s.id); };
  return <>
    <pre className="rsrc" aria-label="Account status">{st}</pre>
    <div className="cacts"><button className="primary" disabled={busy} onClick={() => act("claude auth login 2>&1")}>Sign in</button><button className="chip deny" disabled={busy} onClick={() => act("claude auth logout 2>&1")}>Sign out</button><button className="chip" onClick={refresh}>Refresh</button></div>
  </>;
}

export function StyleScreen({ p }: { p: Project }) {
  const f = useSettingsFile(p.root, "user"); const [names, setNames] = useState<string[]>([]);
  useEffect(() => { (async () => { const out = new Set(["Default", "Explanatory", "Learning"]); for (const d of [(await api.homeDir()) + "/.claude/output-styles", p.root + "/.claude/output-styles"]) (await api.listDir(d).catch(() => [])).forEach((e) => /\.md$/.test(e.name) && out.add(e.name.replace(/\.md$/, ""))); setNames([...out]); })(); }, [p.root]);
  const cur = f.obj.outputStyle || "Default"; const { flash } = useStore();
  return <>
    <div className="small">How Claude writes its answers. Applies from the next message.</div>
    <div className="mlist" role="listbox" aria-label="Output styles">{names.map((n) => <button key={n} role="option" aria-selected={cur === n} className={"mrow2" + (cur === n ? " on" : "")} onClick={() => { f.update((x) => unset(x, "outputStyle", n === "Default" ? "" : n)); flash("Output style: " + n + " (from the next session start)"); }}><span className="mname">{n}</span><span className="mdesc">{({ Default: "Concise software-engineering help", Explanatory: "Explains the why behind choices as it works", Learning: "Teaches, and asks you to write small parts yourself" } as Record<string, string>)[n] ?? "Your custom style"}</span>{cur === n && <span className="mchk">✓</span>}</button>)}</div>
  </>;
}

export function ThemeScreen() {
  const { settings, setSettings } = useStore();
  return <>
    <div className="small">Appearance</div>
    <div className="segs">{(["dark", "light"] as const).map((t) => <button key={t} className={"seg" + (settings.theme === t ? " on" : "")} onClick={() => setSettings({ theme: t })}>{t === "dark" ? "Dark" : "Light"}</button>)}</div>
    <div className="small">Chat font</div>
    <div className="segs">{([["sans", "Sans"], ["serif", "Serif"], ["mono", "Mono"]] as const).map(([v, l]) => <button key={v} className={"seg" + (settings.chatFont === v ? " on" : "")} onClick={() => setSettings({ chatFont: v })}>{l}</button>)}</div>
    <div className="small">Chat text size: {settings.chatSize}px</div>
    <input type="range" min={12} max={22} value={settings.chatSize} aria-label="Chat text size" onChange={(e) => setSettings({ chatSize: Number(e.target.value) })} />
    <div className="small">Interface size</div>
    <div className="segs">{([[0.95, "Small"], [1.1, "Comfortable"], [1.25, "Large"], [1.4, "Extra large"]] as const).map(([v, l]) => <button key={l} className={"seg" + (Math.abs(settings.uiZoom - v) < 0.02 ? " on" : "")} onClick={() => setSettings({ uiZoom: v })}>{l}</button>)}</div>
    <label className="crow3"><span>Vim keys in the message box<small>Esc for normal mode: h j k l w b 0 $ x dd i a o</small></span><input type="checkbox" aria-label="Vim mode" checked={settings.vimInput} onChange={(e) => setSettings({ vimInput: e.target.checked })} /></label>
  </>;
}

export function AddDirScreen({ s }: { s: Session }) {
  const { addDir, flash } = useStore();
  return <>
    <div className="small">Give Claude access to folders outside this project (a shared library, another repo). It reloads on your next message.</div>
    {(s.addDirs ?? []).map((d) => <div key={d} className="srow"><code className="sk">{d}</code><button className="chip" aria-label={`Remove ${d}`} onClick={() => { useStore.setState((st) => ({ projects: st.projects.map((p) => ({ ...p, sessions: p.sessions.map((x) => (x.id === s.id ? { ...x, addDirs: (x.addDirs ?? []).filter((y) => y !== d) } : x)) })) })); useStore.getState().restartSession(s.id); }}>✕</button></div>)}
    {(s.addDirs ?? []).length === 0 && <div className="small">No extra folders.</div>}
    <div className="cacts"><button className="primary" onClick={async () => { const d = await api.pickFolder(); if (d) { addDir(s.id, d); flash("Added " + d.split("/").pop()); } }}>Add a folder…</button></div>
  </>;
}

export function AgentsScreen({ s, onOpen }: { s: Session; onOpen: (id: string) => void }) {
  const runs = collectAgents(s.msgs);
  return <>
    <div className="small"><b>This session</b> — running and finished sub-agents</div>
    {runs.length === 0 && <div className="small">None yet. Ask Claude to “use an agent to…” and it shows up here, live.</div>}
    {runs.map((x) => <button key={x.id} className="mrow2" onClick={() => onOpen(x.id)}><span className={"adot " + x.agent!.status} /><span className="mname">{x.agent!.description || x.agent!.type}</span><span className="mdesc">{x.agent!.type} · {fmtK(x.agent!.tokens)} tokens · {x.agent!.tools} tools{x.agent!.background ? " · background" : ""}</span><span className="mchk">Open ↗</span></button>)}
    <div className="small" style={{ marginTop: 8 }}><b>Available types</b></div>
    {s.info?.agents.length ? s.info.agents.map((a) => <div className="srow" key={a}><span className="sk">{a}</span><span className="sv">available</span></div>) : <div className="small">Send a message first — Claude Code reports them at start.</div>}
  </>;
}

export function RewindScreen({ s, onClose }: { s: Session; onClose: () => void }) {
  const { rewindSession } = useStore();
  const users = s.msgs.map((m, i) => [m, i] as const).filter(([m]) => m.kind === "user" && !m.text.startsWith("!")) as [Extract<Session["msgs"][number], { kind: "user" }>, number][];
  const files = (i: number) => s.msgs.slice(i).filter((m) => m.kind === "checkpoint" && !m.restored).length > 0;
  return <>
    <div className="small">Go back to just before one of your messages. The conversation continues from there, and that message returns to the box so you can change it.</div>
    {users.length === 0 && <div className="small">Nothing to rewind yet.</div>}
    {[...users].reverse().map(([m, i]) => <div key={i} className="rwrow"><span className="rwt">{m.text.slice(0, 90)}</span>
      <button className="chip" aria-label={`Rewind conversation to before “${m.text.slice(0, 20)}”`} onClick={() => { void rewindSession(s.id, i, false); onClose(); }}>Rewind conversation</button>
      {files(i) && <button className="chip" aria-label="Rewind conversation and files" onClick={() => { void rewindSession(s.id, i, true); onClose(); }}>+ files</button>}</div>)}
  </>;
}

/** /btw — ask a quick question about the conversation without adding to it (Claude Code's side_question). */
export function SideScreen({ s }: { s: Session }) {
  const [q, setQ] = useState(""); const [log, setLog] = useState<{ q: string; a: string }[]>([]); const [busy, setBusy] = useState(false);
  const ask = async () => { const t = q.trim(); if (!t || busy) return; setQ(""); setBusy(true); try { const r = await ctl(s.id, "side_question", { question: t }, 90000); setLog((l) => [...l, { q: t, a: String(r.response ?? "(no answer)") }]); } catch (e) { setLog((l) => [...l, { q: t, a: "Error: " + (e as Error).message }]); } setBusy(false); };
  return <>
    <div className="small">A quick question about this conversation. It does not become part of it and does not interrupt Claude.</div>
    {log.map((x, i) => <div key={i} className="sidea"><div className="sideq">{x.q}</div><Rich text={x.a} /></div>)}
    {busy && <div className="small"><span className="spin" /> Thinking…</div>}
    <div className="crow2"><input autoFocus aria-label="Side question" placeholder="Ask on the side…" value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") void ask(); }} /><button className="chip" disabled={!q.trim() || busy} onClick={() => void ask()}>Ask</button></div>
  </>;
}

/** What Claude changed in the workspace, as the CLI counts it, with a jump to Tern's full review. */
export function WorkspaceScreen({ s, onClose }: { s: Session; onClose: () => void }) {
  const [d, setD] = useState<{ stats: { filesCount: number; linesAdded: number; linesRemoved: number }; perFileStats: { path: string; added: number; removed: number; status: string; isUntracked?: boolean }[] } | null>(null); const [err, setErr] = useState("");
  const { setCenter, openFile } = useStore(); const p = useStore((x) => x.projects.find((y) => y.sessions.some((z) => z.id === s.id)));
  useEffect(() => { ctl(s.id, "get_workspace_diff", {}, 30000).then((r) => setD(r.diff)).catch((e) => setErr(String(e.message ?? e))); }, [s.id]);
  if (!d) return err ? <div className="rerr">{err}</div> : <div className="small">Asking Claude Code…</div>;
  return <>
    <div className="small"><b>{d.stats.filesCount}</b> file{d.stats.filesCount === 1 ? "" : "s"} · <span style={{ color: "var(--green)" }}>+{d.stats.linesAdded}</span> <span style={{ color: "var(--red)" }}>−{d.stats.linesRemoved}</span></div>
    {d.perFileStats.map((f) => <button key={f.path} className="mrow2" onClick={() => p && openFile(cwdOf(p, s) + "/" + f.path)}><span className="mname">{f.path.split("/").pop()}</span><span className="mdesc">{f.path} · {f.status}{f.isUntracked ? " · new" : ""}</span><span className="mchk"><span style={{ color: "var(--green)" }}>+{f.added}</span> <span style={{ color: "var(--red)" }}>−{f.removed}</span></span></button>)}
    {d.perFileStats.length === 0 && <div className="small">No changes.</div>}
    <div className="cacts"><button className="primary" onClick={() => { setCenter("review"); onClose(); }}>Open full review</button></div>
  </>;
}

/** Cloud code review of the branch (billed as usage on some plans): shows exactly what the CLI answers. */
export function UltraScreen({ s }: { s: Session }) {
  const [r, setR] = useState<{ status?: string; message?: string; actionUrl?: string; url?: string } | null>(null); const [busy, setBusy] = useState(false); const [err, setErr] = useState("");
  const go = async () => { setBusy(true); setErr(""); try { setR(await ctl(s.id, "ultrareview_launch", {}, 120000)); } catch (e) { setErr(String((e as Error).message)); } setBusy(false); };
  return <>
    <div className="small">Ultrareview sends the current branch to a multi-agent review in the cloud and returns the findings. It can bill as plan usage, so it only starts when you press the button.</div>
    <div className="cacts"><button className="primary" disabled={busy} onClick={go}>{busy ? "Starting…" : "Launch ultrareview"}</button></div>
    {err && <div className="rerr">{err}</div>}
    {r && <div className="card"><div className="chead"><b>{r.status ?? "Result"}</b></div><div className="cbody">{r.message}</div>{(r.actionUrl || r.url) && <div className="cacts"><button className="chip" onClick={() => api.openUrl((r.actionUrl || r.url)!)}>Open {(r.actionUrl || r.url)!.replace(/^https?:\/\//, "").slice(0, 40)}</button></div>}</div>}
  </>;
}

/** Remote Control: lets your claude.ai app / phone drive this session. Off until you switch it on here. */
export function RemoteScreen({ s }: { s: Session }) {
  const [on, setOn] = useState(false); const [err, setErr] = useState(""); const [busy, setBusy] = useState(false);
  const set = async (v: boolean) => { setBusy(true); setErr(""); try { await ctl(s.id, "remote_control", { enabled: v }, 30000); setOn(v); } catch (e) { setErr(String((e as Error).message)); } setBusy(false); };
  return <>
    <div className="small">Remote Control lets the Claude app on your phone or the web continue this session. It needs a claude.ai subscription. While it is on, anyone signed in as you can send this session instructions.</div>
    <div className="cacts">{on ? <button className="chip deny" disabled={busy} onClick={() => set(false)}>Turn off</button> : <button className="primary" disabled={busy} onClick={() => set(true)}>Turn on for this session</button>}</div>
    <div className="small">{on ? "On — open the Claude app and pick this session." : "Off"}</div>
    {err && <div className="rerr">{err}</div>}
  </>;
}

/** Claude in Chrome: browser control for Claude. It must be on when the session starts. */
export function ChromeScreen({ s }: { s: Session }) {
  const { settings, setSettings, restartSession } = useStore();
  const [br, setBr] = useState<string>("");
  useEffect(() => { ctl(s.id, "get_chrome_browsers", {}, 15000).then((r) => setBr(JSON.stringify(r.browsers ?? r, null, 2))).catch((e) => setBr(String((e as Error).message))); }, [s.id, settings.chrome]);
  return <>
    <div className="small">Lets Claude see and drive your Chrome (needs the “Claude in Chrome” extension). Takes effect when the session restarts.</div>
    <label className="crow3"><span>Use Claude in Chrome<small>starts Claude with <code>--chrome</code></small></span><input type="checkbox" aria-label="Claude in Chrome" checked={settings.chrome} onChange={(e) => { setSettings({ chrome: e.target.checked }); restartSession(s.id); }} /></label>
    <pre className="rsrc" aria-label="Chrome status">{br || "Checking…"}</pre>
  </>;
}

type SkillRow = { name: string; display_name?: string; description?: string };
export function SkillsScreen({ s }: { s: Session }) {
  const [rows, setRows] = useState<SkillRow[] | null>(null); const [err, setErr] = useState(""); const [q, setQ] = useState("");
  useEffect(() => { ctl(s.id, "get_skills_dialog", {}, 20000).then((r) => setRows(r.skills ?? [])).catch((e) => setErr(String((e as Error).message))); }, [s.id]);
  if (!rows) return err ? <div className="rerr">{err}</div> : <div className="small">Asking Claude Code…</div>;
  const f = rows.filter((x) => (x.name + (x.description ?? "")).toLowerCase().includes(q.toLowerCase()));
  return <>
    <div className="crow2"><input aria-label="Filter skills" placeholder={`Filter ${rows.length} skills…`} value={q} onChange={(e) => setQ(e.target.value)} /></div>
    {f.map((x) => <div key={x.name} className="srow skillrow"><span className="sk">/{x.name}</span><span className="sv">{(x.description ?? "").slice(0, 160)}</span></div>)}
  </>;
}
