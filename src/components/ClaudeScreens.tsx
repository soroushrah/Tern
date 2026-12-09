import { useEffect, useRef, useState } from "react";
import { ChoicePicker } from "./ChoicePicker";
import { useStore, Session, Project, cwdOf, ctl } from "../lib/store";
import type { BgTask } from "../lib/claude";
import { api } from "../lib/api";
import { fmtK, fmtCost, untilReset } from "./chat";
import { ConfigScreen, PermissionsScreen, HooksScreen, DoctorScreen, AccountScreen, StyleScreen, ThemeScreen, AddDirScreen, AgentsScreen, RewindScreen, SideScreen, WorkspaceScreen, UltraScreen, RemoteScreen, ChromeScreen, SkillsScreen } from "./ClaudeAdmin";

export type Screen = "mcp" | "agents" | "skills" | "plugins" | "usage" | "context" | "cost" | "status" | "memory" | "help" | "model" | "config" | "permissions" | "hooks" | "doctor" | "account" | "style" | "theme" | "adddir" | "rewind" | "ide" | "side" | "workspace" | "ultra" | "remote" | "chrome";
export const SCREEN_CMDS: Record<string, Screen> = { mcp: "mcp", agents: "agents", skills: "skills", plugins: "plugins", usage: "usage", context: "context", cost: "cost", status: "status", memory: "memory", help: "help", config: "config", settings: "config", permissions: "permissions", hooks: "hooks", doctor: "doctor", login: "account", logout: "account", "output-style": "style", theme: "theme", "add-dir": "adddir", rewind: "rewind", ide: "ide", btw: "side", side: "side", changes: "workspace", ultrareview: "ultra", "remote-control": "remote", rc: "remote", chrome: "chrome" };

const Row = ({ k, v, tone }: { k: string; v: React.ReactNode; tone?: string }) => <div className="srow"><span className="sk">{k}</span><span className={"sv " + (tone ?? "")}>{v}</span></div>;
const Bar = ({ f, label, sub }: { f: number; label: string; sub?: string }) => (
  <div className="sbar"><div className="sbl"><span>{label}</span><span>{Math.round(f * 100)}%{sub ? ` · ${sub}` : ""}</span></div><div className="sbt"><div className={"sbf" + (f > 0.85 ? " hot" : f > 0.6 ? " warm" : "")} style={{ width: Math.min(100, f * 100) + "%" }} /></div></div>
);

const MODELS: { id: string; name: string; desc: string; ctx: string }[] = [
  { id: "", name: "Default", desc: "Whatever Claude Code recommends for your plan", ctx: "" },
  { id: "claude-fable-5-2", name: "Fable 5.2", desc: "Most capable. Best for hard, long-running work", ctx: "" },
  { id: "claude-opus-5-5", name: "Opus 5.5", desc: "Deep reasoning and large refactors", ctx: "" },
  { id: "claude-sonnet-5-5", name: "Sonnet 5.5", desc: "Fast and strong everyday coding", ctx: "" },
  { id: "claude-haiku-5-5", name: "Haiku 5.5", desc: "Quickest and cheapest — small edits and questions", ctx: "" },
  { id: "opus[1m]", name: "Opus · 1M context", desc: "Opus with the 1M-token window for huge codebases", ctx: "1M" },
  { id: "sonnet[1m]", name: "Sonnet · 1M context", desc: "Sonnet with the 1M-token window", ctx: "1M" },
  { id: "opusplan", name: "Opus plans, Sonnet builds", desc: "Opus in plan mode, Sonnet while editing — the best price/quality mix", ctx: "" },
];
const EFFORTS: [string, string, string][] = [["", "Default", "Claude Code decides"], ["low", "Low", "Fast, little thinking"], ["medium", "Medium", "Balanced"], ["high", "High", "Think carefully"], ["xhigh", "Extra high", "Hard problems"], ["max", "Max", "No limit on thinking"]];
function ModelPicker({ s }: { s: Session }) {
  const { setModel, setEffort, settings } = useStore();
  const { data, err } = useCtl<{ models: { value: string; resolvedModel: string; displayName: string; description: string; supportsEffort: boolean; supportedEffortLevels?: string[] }[] }>(s.id, "list_models");
  const [custom, setCustom] = useState("");
  const cur = s.modelPref ?? (settings.model || "");
  const list = data ? data.models.map((m) => ({ id: m.value === "default" ? "" : m.value, name: m.displayName, desc: m.description, efforts: m.supportsEffort ? m.supportedEffortLevels ?? [] : [], resolved: m.resolvedModel })) : MODELS.map((m) => ({ ...m, efforts: ["low", "medium", "high", "xhigh", "max"], resolved: m.id }));
  const active = (id: string) => (id === "" ? cur === "" : cur === id);
  const sel = list.find((m) => active(m.id)) ?? list[0];
  const efforts = EFFORTS.filter(([v]) => v === "" || (sel?.efforts ?? []).includes(v));
  return <>
    <div className="small">Current: <b>{s.model ?? "not started yet"}</b>{s.window ? ` · ${fmtK(s.window)} context` : ""}. {data ? "The list comes from your Claude Code." : err ? "Showing the built-in list (" + err + ")." : "Loading the list from Claude Code…"}</div>
    <div className="mlist" role="listbox" aria-label="Models">{list.map((m) => <button key={m.id || "default"} role="option" aria-selected={active(m.id)} className={"mrow2" + (active(m.id) ? " on" : "")} onClick={() => setModel(s.id, m.id)}>
      <span className="mname">{m.name}</span><span className="mdesc">{m.desc}</span>{active(m.id) && <span className="mchk">✓</span>}</button>)}</div>
    <div className="crow2"><input aria-label="Custom model id" placeholder="Other model id or alias…" value={custom} onChange={(e) => setCustom(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && custom.trim()) { setModel(s.id, custom.trim()); setCustom(""); } }} /><button className="chip" disabled={!custom.trim()} onClick={() => { setModel(s.id, custom.trim()); setCustom(""); }}>Use</button></div>
    <div className="small" style={{ marginTop: 8 }}>Effort — how hard it thinks{efforts.length <= 1 && sel ? " (this model has no effort levels)" : ""}</div>
    <div className="mlist" role="listbox" aria-label="Effort">{efforts.map(([v, l, d]) => { const on = (s.effort ?? (settings.effort || "")) === v; return <button key={v || "d"} role="option" aria-selected={on} className={"mrow2" + (on ? " on" : "")} onClick={() => setEffort(s.id, v)}><span className="mname">{l}</span><span className="mdesc">{d}</span>{on && <span className="mchk">✓</span>}</button>; })}</div>
  </>;
}

/** Loads something from the live Claude process (its own control channel), so these screens show what the CLI knows, not a copy. */
export function useCtl<T = any>(sid: string, subtype: string, extra: Record<string, unknown> = {}, deps: unknown[] = []) {
  const [data, setData] = useState<T | null>(null); const [err, setErr] = useState(""); const [n, setN] = useState(0);
  useEffect(() => { let dead = false; setErr(""); ctl(sid, subtype, extra, 20000).then((r) => { if (!dead) setData(r as T); }).catch((e) => { if (!dead) setErr(String(e.message ?? e)); }); return () => { dead = true; }; /* eslint-disable-next-line */ }, [sid, subtype, n, ...deps]);
  return { data, err, reload: () => setN((x) => x + 1) };
}
const Loading = ({ err }: { err: string }) => err ? <div className="rerr">{err}</div> : <div className="small">Asking Claude Code…</div>;

function LiveMcp({ s }: { s: Session }) {
  const { data, err, reload } = useCtl<{ mcpServers: { name: string; status: string; tools?: unknown[]; transport?: string; scope?: string; error?: string }[] }>(s.id, "mcp_status");
  const act = async (sub: string, extra: Record<string, unknown>) => { try { await ctl(s.id, sub, extra, 30000); } catch (e) { useStore.getState().flash(String((e as Error).message).slice(0, 100)); } reload(); };
  if (!data) return <Loading err={err} />;
  return <>{data.mcpServers.map((m) => <div key={m.name} className="drow"><span className={"adot " + (m.status === "connected" ? "done" : m.status === "pending" ? "running" : "failed")} /><span className="dn">{m.name}</span>
    <span className="dd">{m.status}{m.tools ? ` · ${m.tools.length} tool${m.tools.length === 1 ? "" : "s"}` : ""}{m.scope ? ` · ${m.scope}` : ""}{m.error ? ` · ${m.error}` : ""}</span>
    <button className="chip" onClick={() => act("mcp_reconnect", { serverName: m.name })}>Reconnect</button>
    <button className="chip" onClick={() => act("mcp_toggle", { serverName: m.name, enabled: m.status === "disabled" })}>{m.status === "disabled" ? "Enable" : "Disable"}</button></div>)}
    {data.mcpServers.length === 0 && <div className="small">No MCP servers configured. Add one with <code>claude mcp add</code> or in settings.</div>}</>;
}
function LiveContext({ s }: { s: Session }) { return s.engine === "cli" ? <CliContext s={s} /> : <StreamContext s={s} />; }
/** CLI engine: how full the context is (the CLI's status line); the breakdown by category is the CLI's own /context. */
function CliContext({ s }: { s: Session }) {
  if (!s.ctx || !s.window) return <div className="small">Claude Code reports this after its first answer in this session.</div>;
  const p = s.ctxParts;
  return <>
    <Bar f={s.ctx / s.window} label={`Context · ${s.model ?? ""}`} sub={`${fmtK(s.ctx)} of ${fmtK(s.window)}`} />
    {p && <><Row k="From cache" v={fmtK(p.cacheRead) + " tokens"} /><Row k="Written to cache" v={fmtK(p.cacheWrite) + " tokens"} /><Row k="New input" v={fmtK(p.input) + " tokens"} /><Row k="Last answer" v={fmtK(p.output) + " tokens"} /></>}
    <div className="crow2" style={{ marginTop: 10 }}><button className="chip" onClick={() => { void useStore.getState().send("/context", s.id); }}>Full breakdown (the CLI's /context)</button></div>
  </>;
}
function StreamContext({ s }: { s: Session }) {
  const { data, err } = useCtl<{ categories: { id: string; name: string; tokens: number; kind: string }[]; totalTokens: number; maxTokens: number; percentage: number; model: string; mcpTools?: { name: string; tokens: number; serverName: string }[] }>(s.id, "get_context_usage");
  if (!data) return <Loading err={err} />;
  const used = data.categories.filter((c) => c.kind !== "free" && c.tokens > 0).sort((a, b) => b.tokens - a.tokens);
  return <>
    <Bar f={data.totalTokens / data.maxTokens} label={`Context · ${data.model}`} sub={`${fmtK(data.totalTokens)} of ${fmtK(data.maxTokens)}`} />
    {used.map((c) => <Row key={c.id} k={c.name} v={fmtK(c.tokens) + " tokens"} />)}
    <div className="small">Use <code>/compact</code> to summarize, or start a new session when this fills up.</div>
  </>;
}
function LiveUsage({ s }: { s: Session }) {
  const { data, err } = useCtl<{ session: { total_cost_usd: number; total_duration_ms: number }; subscription_type?: string; rate_limits?: Record<string, { utilization: number; resets_at: string } | null> }>(s.id, "get_usage");
  if (!data) return <Loading err={err} />;
  const win = (k: string, label: string) => { const r = data.rate_limits?.[k]; return r ? <Bar key={k} f={r.utilization / 100} label={label} sub={`resets in ${untilReset(new Date(r.resets_at).getTime() / 1000)}`} /> : null; };
  return <>
    {data.subscription_type && <Row k="Plan" v={data.subscription_type} />}
    {win("five_hour", "5-hour window")}{win("seven_day", "Weekly window")}{win("seven_day_opus", "Weekly · Opus")}{win("seven_day_sonnet", "Weekly · Sonnet")}
    {!data.rate_limits && <div className="small">Plan limits are not available for this account.</div>}
    <Row k="This session" v={fmtCost(s.engine === "cli" ? s.cost : data.session.total_cost_usd)} />
  </>;
}
function LiveStatus({ s }: { s: Session }) {
  const { data, err } = useCtl<{ sections: { title: string; rows: { label: string; value: string }[] }[] }>(s.id, "get_status");
  if (!data) return <Loading err={err} />;
  return <>{data.sections.map((sec) => <div key={sec.title}><div className="small"><b>{sec.title}</b></div>{sec.rows.map((r) => <Row key={r.label} k={r.label} v={r.value} />)}</div>)}</>;
}

function Memory({ p, s }: { p: Project; s: Session }) {
  const { flash } = useStore();
  const files = [`${cwdOf(p, s)}/CLAUDE.md`, "~/.claude/CLAUDE.md"];
  const [which, setWhich] = useState(0); const [text, setText] = useState(""); const [path, setPath] = useState(""); const [dirty, setDirty] = useState(false);
  useEffect(() => {
    (async () => {
      let f = files[which];
      if (f.startsWith("~")) { const h = await api.homeDir().catch(() => ""); f = h ? h + f.slice(1) : f; }
      setPath(f); setDirty(false);
      setText(await api.readFile(f).catch(() => ""));
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [which]);
  return (
    <div className="mem">
      <div className="segs">{["This project", "All projects"].map((l, i) => <button key={l} className={"seg" + (i === which ? " on" : "")} onClick={() => setWhich(i)}>{l}</button>)}</div>
      <div className="small">{path}{text === "" && " (new file)"}</div>
      <textarea aria-label="CLAUDE.md" value={text} onChange={(e) => { setText(e.target.value); setDirty(true); }} placeholder="Instructions Claude reads at the start of every session in this project…" />
      <div className="cacts"><button className="primary" disabled={!dirty} onClick={() => api.writeFile(path, text).then(() => { setDirty(false); flash("Saved " + path.split("/").pop()); }).catch((e) => flash(String(e).slice(0, 100)))}>Save</button></div>
    </div>
  );
}

export function ClaudeScreen({ screen, p, s, onClose, onOpenAgent }: { screen: Screen; p: Project; s: Session; onClose: () => void; onOpenAgent?: (id: string) => void }) {
  const i = s.info;
  const title: Record<Screen, string> = { mcp: "MCP servers", agents: "Agents", skills: "Skills", plugins: "Plugins", usage: "Usage", context: "Context", cost: "Cost", status: "Status", memory: "Memory", help: "Commands", model: "Model & effort", config: "Claude settings", permissions: "Permissions", hooks: "Hooks", doctor: "Health check", account: "Account", style: "Output style", theme: "Appearance", adddir: "Extra folders", rewind: "Rewind", ide: "IDE", side: "Side question", workspace: "Changes", ultra: "Ultrareview", remote: "Remote Control", chrome: "Claude in Chrome" };
  const none = (what: string) => <div className="small">{i ? `No ${what} reported by Claude Code.` : "Send a message first. Claude Code reports these when the session starts."}</div>;
  const body = () => {
    switch (screen) {
      case "mcp": return <LiveMcp s={s} />;
      case "agents": return <AgentsScreen s={s} onOpen={(id) => { onClose(); onOpenAgent?.(id); }} />;
      case "config": return <ConfigScreen p={p} />;
      case "permissions": return <PermissionsScreen p={p} />;
      case "hooks": return <HooksScreen p={p} />;
      case "doctor": return <DoctorScreen p={p} s={s} />;
      case "account": return <AccountScreen p={p} s={s} />;
      case "style": return <StyleScreen p={p} />;
      case "theme": return <ThemeScreen />;
      case "adddir": return <AddDirScreen s={s} />;
      case "rewind": return <RewindScreen s={s} onClose={onClose} />;
      case "side": return <SideScreen s={s} />;
      case "workspace": return <WorkspaceScreen s={s} onClose={onClose} />;
      case "ultra": return <UltraScreen s={s} />;
      case "remote": return <RemoteScreen s={s} />;
      case "chrome": return <ChromeScreen s={s} />;
      case "ide": return <div className="small">Tern <i>is</i> your IDE: Claude already sees the files you have open, your selection (⌘⌥K) and git changes, and edits appear in the editor with a diff. Nothing to connect.</div>;
      case "skills": return <SkillsScreen s={s} />;
      case "plugins": return i?.plugins.length ? i.plugins.map((a) => <Row key={a} k={a} v="enabled" />) : none("plugins");
      case "usage": return <LiveUsage s={s} />;
      case "context": return <LiveContext s={s} />;
      case "cost": return <>
        <Row k="Session cost" v={fmtCost(s.cost)} /><Row k="Turns" v={s.turns} /><Row k="Input (fresh)" v={fmtK(s.usage.input)} /><Row k="Output" v={fmtK(s.usage.output)} />
        <Row k="Thinking" v={fmtK(s.usage.thinking)} /><Row k="Cache read / write" v={`${fmtK(s.usage.cacheRead)} / ${fmtK(s.usage.cacheWrite)}`} />
      </>;
      case "status": return <LiveStatus s={s} />;
      case "memory": return <Memory p={p} s={s} />;
      case "model": return <ModelPicker s={s} />;
      case "help": return <>{["/resume — open an earlier conversation", "/clear — start a fresh session", "/compact — summarize to free context", "/model — model & effort", "/mcp /agents /skills /plugins — what is available", "/usage /context /cost /status — meters", "/memory — edit CLAUDE.md", "@file — attach a file by name", "Paste an image to attach it", "Esc / ⌃C — interrupt"].map((t) => <div className="small hl" key={t}>{t}</div>)}</>;
    }
  };
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => { // keyboard works wherever focus is (even if the message box kept it): ↑/↓ move, Enter picks, Esc closes
    const el = root.current; if (el && !el.contains(document.activeElement)) el.focus();
    const onKey = (e: KeyboardEvent) => {
      const root_ = root.current; if (!root_ || e.metaKey || e.ctrlKey || e.altKey) return;
      const t = e.target as HTMLElement;
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); return; }
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      const inside = root_.contains(t);
      if (inside && (t.tagName === "SELECT" || t.tagName === "TEXTAREA" || (t as HTMLInputElement).type === "number")) return; // those use ↑/↓ themselves
      if (!inside && t.tagName !== "TEXTAREA" && t.tagName !== "BODY") return;
      const items = Array.from(root_.querySelectorAll<HTMLElement>("[role=option], .seg, .mrow2, input:not([type=hidden]), select, textarea, .sbody button, .sbody a[href]")).filter((x) => !(x as HTMLButtonElement).disabled && x.offsetParent !== null); if (!items.length) return;
      e.preventDefault(); e.stopPropagation(); let i = items.indexOf(document.activeElement as HTMLElement); if (i < 0) i = items.findIndex((x) => x.getAttribute("aria-selected") === "true");
      const nx = items[e.key === "ArrowDown" ? (i + 1) % items.length : (i <= 0 ? items.length - 1 : i - 1)]; nx.focus(); nx.scrollIntoView({ block: "nearest" });
    };
    document.addEventListener("keydown", onKey, true); return () => document.removeEventListener("keydown", onKey, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [screen]);
  return (
    <div className="screen" ref={root} role="dialog" aria-label={title[screen]} tabIndex={-1}>
      <div className="shead"><b>{title[screen]}</b><span className="spacer" /><button className="iconbtn" aria-label="Close" onClick={onClose}>✕</button></div>
      <div className="sbody">{body()}</div>
    </div>
  );
}

/** A background command: its output so far (polled), with Stop. */
export function TaskView({ sid, task, id, onClose }: { sid: string; task?: BgTask; id: string; onClose: () => void }) {
  const [out, setOut] = useState(""); const [done, setDone] = useState(false); const { stopTask } = useStore();
  useEffect(() => {
    let dead = false;
    const poll = async () => { try { const r = await ctl(sid, "get_task_output", { task_id: id }, 8000); if (!dead) setOut(String(r.output ?? "")); } catch { /* keep last */ } };
    void poll(); const t = setInterval(poll, 2000); return () => { dead = true; clearInterval(t); };
  }, [sid, id]);
  useEffect(() => { if (!task) setDone(true); }, [task]);
  return (
    <div className="screen" role="dialog" aria-label="Background task">
      <div className="shead"><b>{task?.description || "Background task"}</b><span className={"astatus " + (done ? "done" : "running")} style={{ marginLeft: 10 }}>{done ? "Finished" : "Running…"}</span><span className="spacer" />
        {!done && <button className="chip deny" onClick={() => void stopTask(sid, id)}>Stop</button>}<button className="iconbtn" aria-label="Close" onClick={onClose}>✕</button></div>
      <div className="sbody"><pre className="rsrc" style={{ maxHeight: "none", whiteSpace: "pre-wrap" }}>{out || (done ? "(no output)" : "Waiting for output…")}</pre></div>
    </div>
  );
}

/** /model — only models, like /resume: filter, ↑/↓, Enter. */
export function ModelChoice({ s, onClose }: { s: Session; onClose: () => void }) {
  const { setModel, settings } = useStore();
  const { data, err } = useCtl<{ models: { value: string; resolvedModel: string; displayName: string; description: string }[] }>(s.id, "list_models");
  const cur = s.modelPref ?? (settings.model || "");
  const items = (data ? data.models.map((m) => ({ id: m.value === "default" ? "" : m.value, name: m.displayName, desc: m.description })) : MODELS.map((m) => ({ id: m.id, name: m.name, desc: m.desc }))).map((m) => ({ ...m, on: m.id === cur, badge: m.id || "default" }));
  return <ChoicePicker title="Choose a model" placeholder="Choose a model… (or type any model id)" items={items} onClose={onClose}
    note={`Current: ${s.model ?? "not started yet"}${s.window ? ` · ${fmtK(s.window)} context` : ""}. ${data ? "List from your Claude Code." : err ? "Built-in list (" + err + ")." : "Loading the list from Claude Code…"}`}
    custom={(q) => (/^[\w.\-\[\]:/]+$/.test(q) ? { id: q, name: `Use “${q}”`, desc: "Any model id or alias Claude Code accepts", badge: "custom" } : null)}
    onPick={(c) => { setModel(s.id, c.id); onClose(); }} />;
}
/** /effort — only effort levels. */
export function EffortChoice({ s, onClose }: { s: Session; onClose: () => void }) {
  const { setEffort, settings } = useStore();
  const { data } = useCtl<{ models: { value: string; supportsEffort: boolean; supportedEffortLevels?: string[] }[] }>(s.id, "list_models");
  const cur = s.effort ?? (settings.effort || ""); const cm = s.modelPref ?? (settings.model || "");
  const m = data?.models.find((x) => (x.value === "default" ? "" : x.value) === cm) ?? data?.models[0];
  const ok = m ? (m.supportsEffort ? m.supportedEffortLevels ?? [] : []) : ["low", "medium", "high", "xhigh", "max"];
  const items = EFFORTS.filter(([v]) => v === "" || ok.includes(v)).map(([v, l, d]) => ({ id: v, name: l, desc: d, on: v === cur }));
  return <ChoicePicker title="Choose effort" placeholder="Choose how hard it thinks…" items={items} onClose={onClose}
    note={ok.length ? "How hard Claude thinks before answering." : "This model has no effort levels."} onPick={(c) => { setEffort(s.id, c.id); onClose(); }} />;
}
