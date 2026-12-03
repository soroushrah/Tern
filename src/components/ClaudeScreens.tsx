import { useEffect, useState } from "react";
import { useStore, Session, Project, cwdOf } from "../lib/store";
import { api } from "../lib/api";
import { fmtK, fmtCost, untilReset } from "./chat";

export type Screen = "mcp" | "agents" | "skills" | "plugins" | "usage" | "context" | "cost" | "status" | "memory" | "help" | "model";
export const SCREEN_CMDS: Record<string, Screen> = { mcp: "mcp", agents: "agents", skills: "skills", plugins: "plugins", usage: "usage", context: "context", cost: "cost", status: "status", memory: "memory", help: "help", model: "model" };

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
  const [custom, setCustom] = useState("");
  const cur = s.modelPref ?? (settings.model || "");
  const active = (id: string) => (id ? cur === id || (s.model ?? "").includes(id.replace(/\[1m\]/, "")) && cur === id : cur === "");
  return <>
    <div className="small">Current: <b>{s.model ?? "not started yet"}</b>{s.window ? ` · ${fmtK(s.window)} context` : ""}. Changes apply to the next message{s.status === "working" ? " (now: " + "switching live" + ")" : ""}.</div>
    <div className="mlist" role="listbox" aria-label="Models">{MODELS.map((m) => <button key={m.id || "default"} role="option" aria-selected={active(m.id)} className={"mrow2" + (active(m.id) ? " on" : "")} onClick={() => setModel(s.id, m.id)}>
      <span className="mname">{m.name}{m.ctx && <em>{m.ctx}</em>}</span><span className="mdesc">{m.desc}</span>{active(m.id) && <span className="mchk">✓</span>}</button>)}</div>
    <div className="crow2"><input aria-label="Custom model id" placeholder="Other model id or alias…" value={custom} onChange={(e) => setCustom(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter" && custom.trim()) { setModel(s.id, custom.trim()); setCustom(""); } }} /><button className="chip" disabled={!custom.trim()} onClick={() => { setModel(s.id, custom.trim()); setCustom(""); }}>Use</button></div>
    <div className="small" style={{ marginTop: 8 }}>Effort — how hard it thinks</div>
    <div className="mlist" role="listbox" aria-label="Effort">{EFFORTS.map(([v, l, d]) => { const on = (s.effort ?? (settings.effort || "")) === v; return <button key={v || "d"} role="option" aria-selected={on} className={"mrow2" + (on ? " on" : "")} onClick={() => setEffort(s.id, v)}><span className="mname">{l}</span><span className="mdesc">{d}</span>{on && <span className="mchk">✓</span>}</button>; })}</div>
  </>;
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

export function ClaudeScreen({ screen, p, s, onClose }: { screen: Screen; p: Project; s: Session; onClose: () => void }) {
  const rate = useStore((x) => x.rate);
  const i = s.info;
  const title: Record<Screen, string> = { mcp: "MCP servers", agents: "Agents", skills: "Skills", plugins: "Plugins", usage: "Usage", context: "Context", cost: "Cost", status: "Status", memory: "Memory", help: "Commands", model: "Model & effort" };
  const none = (what: string) => <div className="small">{i ? `No ${what} reported by Claude Code.` : "Send a message first. Claude Code reports these when the session starts."}</div>;
  const body = () => {
    switch (screen) {
      case "mcp": return i?.mcp.length ? i.mcp.map((m) => <Row key={m.name} k={m.name} v={m.status} tone={m.status === "connected" ? "ok" : m.status === "failed" ? "bad" : ""} />) : none("MCP servers");
      case "agents": return i?.agents.length ? i.agents.map((a) => <Row key={a} k={a} v="available" />) : none("agents");
      case "skills": return i?.skills.length ? i.skills.map((a) => <Row key={a} k={a} v={`/${a}`} />) : none("skills");
      case "plugins": return i?.plugins.length ? i.plugins.map((a) => <Row key={a} k={a} v="enabled" />) : none("plugins");
      case "usage": return <>
        {rate?.five ? <Bar f={rate.five.used > 1 ? rate.five.used / 100 : rate.five.used} label="5-hour window" sub={`resets in ${untilReset(rate.five.resets)}`} /> : <div className="small">No plan usage reported yet — it appears after the first reply.</div>}
        {rate?.week && <Bar f={rate.week.used > 1 ? rate.week.used / 100 : rate.week.used} label="Weekly window" sub={`resets in ${untilReset(rate.week.resets)}`} />}
      </>;
      case "context": return <>
        {s.ctx && s.window ? <Bar f={s.ctx / s.window} label="Context window" sub={`${fmtK(s.ctx)} of ${fmtK(s.window)}`} /> : <div className="small">Nothing measured yet.</div>}
        <Row k="Cached reads (session)" v={fmtK(s.usage.cacheRead)} /><Row k="Cache writes" v={fmtK(s.usage.cacheWrite)} />
        <div className="small">Use <code>/compact</code> to summarize the conversation when it gets full.</div>
      </>;
      case "cost": return <>
        <Row k="Session cost" v={fmtCost(s.cost)} /><Row k="Turns" v={s.turns} /><Row k="Input (fresh)" v={fmtK(s.usage.input)} /><Row k="Output" v={fmtK(s.usage.output)} />
        <Row k="Thinking" v={fmtK(s.usage.thinking)} /><Row k="Cache read / write" v={`${fmtK(s.usage.cacheRead)} / ${fmtK(s.usage.cacheWrite)}`} />
      </>;
      case "status": return <>
        <Row k="Model" v={s.model ?? "—"} /><Row k="Claude Code" v={i?.version ?? "—"} /><Row k="Folder" v={cwdOf(p, s)} /><Row k="Session" v={s.cliId ?? "not started"} />
        <Row k="Permission mode" v={s.mode} /><Row k="Tools" v={i?.tools ?? "—"} /><Row k="MCP servers" v={i ? `${i.mcp.filter((m) => m.status === "connected").length}/${i.mcp.length} connected` : "—"} />
      </>;
      case "memory": return <Memory p={p} s={s} />;
      case "model": return <ModelPicker s={s} />;
      case "help": return <>{["/resume — open an earlier conversation", "/clear — start a fresh session", "/compact — summarize to free context", "/model — model & effort", "/mcp /agents /skills /plugins — what is available", "/usage /context /cost /status — meters", "/memory — edit CLAUDE.md", "@file — attach a file by name", "Paste an image to attach it", "Esc / ⌃C — interrupt"].map((t) => <div className="small hl" key={t}>{t}</div>)}</>;
    }
  };
  return (
    <div className="screen" role="dialog" aria-label={title[screen]}>
      <div className="shead"><b>{title[screen]}</b><span className="spacer" /><button className="iconbtn" aria-label="Close" onClick={onClose}>✕</button></div>
      <div className="sbody">{body()}</div>
    </div>
  );
}
