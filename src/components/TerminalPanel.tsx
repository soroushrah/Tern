import { useEffect, useRef } from "react";
import "@xterm/xterm/css/xterm.css";
import { api } from "../lib/api";
import { useStore, Project } from "../lib/store";
import { Icon } from "./ui";
import { openShell, make, retheme, dropTerm } from "../lib/terms";
export { dropTerm };

const RUN_ICON: Record<string, { n: string; c: string; label: string }> = {
  ok: { n: "check", c: "var(--green)", label: "finished" }, fail: { n: "x", c: "var(--red)", label: "failed" },
  stopped: { n: "stop", c: "var(--fa)", label: "stopped" }, skipped: { n: "x", c: "var(--fa)", label: "skipped" },
};

export function TerminalPanel({ p }: { p: Project }) {
  const { openTerm, closeTerm, setTerm, settings, runs, stopRun, rerunRun, askFix } = useStore();
  const host = useRef<HTMLDivElement>(null);
  const active = p.activeTerm ?? p.terms[0]?.id;

  useEffect(() => {
    const h = host.current; if (!h || !active) return;
    const isRun = !!p.terms.find((t) => t.id === active)?.run;
    const i = isRun ? make(active) : openShell(active, p.root);
    h.replaceChildren(i.el);
    const doFit = () => { try { i.fit.fit(); api.termResize(active, i.term.cols, i.term.rows); } catch { /* hidden */ } };
    doFit(); i.term.focus();
    const ro = new ResizeObserver(doFit); ro.observe(h);
    return () => ro.disconnect();
  }, [active, p.root]);
  useEffect(() => { retheme(); }, [settings.theme]);

  return (
    <section className="island term" aria-label="Terminal">
      <div className="stabs" role="tablist">
        {p.terms.map((t) => (
          <button key={t.id} role="tab" aria-selected={t.id === active} className={"stab" + (t.id === active ? " active" : "")} onClick={() => setTerm(t.id)}>
            {t.run && runs[t.id] ? (runs[t.id].status === "running" ? <span className="spin" aria-label="running" /> : runs[t.id].status === "queued" ? <span className="qdot" title="Waiting for the other build (saves RAM)" /> : <Icon n={RUN_ICON[runs[t.id].status].n} s={13} c={RUN_ICON[runs[t.id].status].c} />) : <Icon n="term" s={13} />}<span className="stitle">{t.title}</span>
            <span role="button" aria-label={`Close ${t.title}`} className="x" onClick={(e) => { e.stopPropagation(); dropTerm(t.id); closeTerm(t.id); }}><Icon n="x" s={12} /></span>
          </button>
        ))}
        <button className="iconbtn" aria-label="New terminal" onClick={openTerm}><Icon n="plus" /></button>
        <span className="spacer" />
        {active && runs[active] && (runs[active].status === "running" || runs[active].status === "queued"
          ? <button className="chip" aria-label="Stop task" onClick={() => stopRun(active)}><Icon n="stop" s={12} />Stop</button>
                    : <>{runs[active].status === "fail" && <button className="chip fixbtn" aria-label="Ask Claude to fix" title="Send the command and its output to a new Claude session" onClick={() => askFix(active)}><Icon n="spark" s={12} />Ask Claude to fix</button>}
            <button className="chip" aria-label="Run again" onClick={() => rerunRun(active)}><Icon n="play" s={12} />Run again</button></>)}
      </div>
      <div className="termhost" ref={host} />
    </section>
  );
}
