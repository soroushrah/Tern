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
  const { setModel, setEffort, settings } = useStore();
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
      case "model": return <>
        <div className="small">Model</div>
        <div className="segs">{[["", "Default"], ["opus", "Opus"], ["sonnet", "Sonnet"], ["haiku", "Haiku"]].map(([v, l]) => <button key={v} className={"seg" + ((s.modelPref ?? settings.model ?? "") === v ? " on" : "")} onClick={() => setModel(s.id, v)}>{l}</button>)}</div>
        <div className="small">Effort</div>
        <div className="segs">{[["", "Default"], ["low", "Low"], ["medium", "Medium"], ["high", "High"], ["xhigh", "Extra"], ["max", "Max"]].map(([v, l]) => <button key={v} className={"seg" + ((s.effort ?? settings.effort ?? "") === v ? " on" : "")} onClick={() => setEffort(s.id, v)}>{l}</button>)}</div>
      </>;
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
