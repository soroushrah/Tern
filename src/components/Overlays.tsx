import { useEffect, useMemo, useRef, useState } from "react";
import { useStore, Project } from "../lib/store";
import { api, Symbol, TextHit } from "../lib/api";
import { fuzzyFilter } from "../lib/fuzzy";
import { label } from "../lib/keymap";
import { Badge, Icon, base } from "./ui";
import { runAction } from "../lib/actions";

const filesCache = new Map<string, string[]>();
const symCache = new Map<string, Symbol[]>();
let includeVendor = false; // remembered between openings, like PhpStorm's "include non-project items"
type Item = { key: string; kind: "file" | "action" | "sym" | "text"; title: string; sub: string; path?: string; actionId?: string; keys?: string; line?: number; col?: number; sk?: string };
const TABS: [string, string][] = [["all", "All"], ["classes", "Classes"], ["files", "Files"], ["symbols", "Symbols"], ["actions", "Actions"], ["text", "Text"], ["recent", "Recent"]];
const CLASS_KINDS = new Set(["class", "interface", "trait", "enum", "struct", "type", "mod"]);

export function SearchEverywhere({ p }: { p: Project }) {
  const { setOverlay, openFile, keymap, searchTab, searchQ, searchScope } = useStore();
  const [scope, setScope] = useState(searchScope); // folder to search in (Find in Files "In Directory")
  const [q, setQ] = useState(searchQ); const [sel, setSel] = useState(0); const [tab, setTab] = useState(searchScope ? "text" : searchTab);
  const [inc, setInc] = useState(includeVendor);
  const ck = p.root + (inc ? "+v" : "");
  const [files, setFiles] = useState<string[]>(filesCache.get(ck) ?? []);
  const [syms, setSyms] = useState<Symbol[]>(symCache.get(ck) ?? []);
  const [loading, setLoading] = useState(false);
  const [hits, setHits] = useState<TextHit[]>([]);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    includeVendor = inc;
    if (filesCache.has(ck) && symCache.has(ck)) { setFiles(filesCache.get(ck)!); setSyms(symCache.get(ck)!); return; }
    setLoading(true);
    Promise.all([
      api.searchFiles(p.root, inc).then((f) => { filesCache.set(ck, f); setFiles(f); }),
      api.indexSymbols(p.root, inc).then((s) => { symCache.set(ck, s); setSyms(s); }),
    ]).finally(() => setLoading(false));
  }, [ck]);
  useEffect(() => {
    if (tab !== "text" || q.length < 2) { setHits([]); return; }
    const t = setTimeout(() => api.searchText(scope || p.root, q, inc || !!scope).then(setHits), 200); // a chosen folder is searched in full, even if git-ignored
    return () => clearTimeout(t);
  }, [q, tab, p.root, inc, scope]);

  const items = useMemo<Item[]>(() => {
    const rel = (f: string) => f.replace(p.root + "/", "");
    const recent = [...p.tabs.map((t) => t.path)].reverse();
    const fileItems = (list: string[], n: number): Item[] => fuzzyFilter(list, q, rel, n).map((f) => ({ key: f, kind: "file", title: base(f), sub: rel(f).slice(0, rel(f).length - base(f).length).replace(/\/$/, ""), path: f }));
    const symItems = (list: Symbol[], n: number): Item[] => fuzzyFilter(list, q, (s) => s.name, n).map((s) => ({ key: s.path + s.line + s.name, kind: "sym", title: s.name, sub: `${s.kind} · ${rel(s.path)}:${s.line}`, path: s.path, line: s.line, sk: s.kind }));
    const actItems = (n: number): Item[] => fuzzyFilter(keymap, q, (a) => a.title, n).map((a) => ({ key: a.id, kind: "action", title: a.title, sub: "Action", actionId: a.id, keys: a.keys[0] }));
    switch (tab) {
      case "files": return fileItems(files, 50);
      case "recent": return fileItems(recent, 50);
      case "classes": return symItems(syms.filter((s) => CLASS_KINDS.has(s.kind)), 50);
      case "symbols": return symItems(syms.filter((s) => !CLASS_KINDS.has(s.kind)), 50);
      case "actions": return actItems(30);
      case "text": return hits.map((h) => ({ key: h.path + h.line + h.col, kind: "text", title: h.text, sub: `${rel(h.path)}:${h.line}`, path: h.path, line: h.line, col: h.col }));
      default:
        return q ? [...symItems(syms.filter((s) => CLASS_KINDS.has(s.kind)), 8), ...fileItems(files, 15), ...symItems(syms.filter((s) => !CLASS_KINDS.has(s.kind)), 6), ...actItems(6)]
                 : [...fileItems(recent, 8).map((i) => ({ ...i, sub: "Recent" })), ...actItems(6)];
    }
  }, [q, tab, files, syms, hits, p, keymap]);

  useEffect(() => setSel(0), [q, tab]);
  const run = (it?: Item) => {
    if (!it) return; setOverlay(null);
    if (it.path) openFile(it.path, it.line ? { line: it.line, col: it.col } : undefined);
    if (it.actionId) setTimeout(() => runAction(it.actionId!), 0);
  };
  const key = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") setOverlay(null);
    else if (e.key === "ArrowDown") { e.preventDefault(); setSel((s) => Math.min(s + 1, items.length - 1)); }
    else if (e.key === "ArrowUp") { e.preventDefault(); setSel((s) => Math.max(s - 1, 0)); }
    else if (e.key === "Enter") { e.preventDefault(); run(items[sel]); }
    else if (e.key === "Tab") { e.preventDefault(); const ids = TABS.map((t) => t[0]); setTab(ids[(ids.indexOf(tab) + (e.shiftKey ? ids.length - 1 : 1)) % ids.length]); }
  };
  const GLYPH: Record<string, string> = { class: "C", interface: "I", trait: "T", enum: "E", struct: "S", type: "T", mod: "M", function: "ƒ" };
  return (
    <div className="scrim" onMouseDown={() => setOverlay(null)}>
      <div className="modal" role="dialog" aria-label="Search everywhere" onMouseDown={(e) => e.stopPropagation()} style={{ width: 760 }}>
        <div className="mhead"><Icon n="search" s={18} c="var(--blue)" />{scope && <button className="scopechip" title="Search the whole project instead" aria-label="Search scope" onClick={() => { setScope(""); input.current?.focus(); }}><Icon n="folder" s={12} />{scope.replace(p.root + "/", "")}<Icon n="x" s={11} /></button>}<input ref={input} value={q} onChange={(e) => setQ(e.target.value)} onKeyDown={key} placeholder={tab === "text" ? (scope ? "Find in this folder…" : "Find in files…") : "Search files, classes, symbols and actions…"} aria-label="Search" /><kbd>esc</kbd></div>
        <div className="mtabs">{TABS.map(([id, name]) => <button key={id} className={id === tab ? "on" : ""} onClick={() => { setTab(id); input.current?.focus(); }}>{name}</button>)}</div>
        <div className="mlist" role="listbox">
          {items.length === 0 && <div className="mempty">{tab === "text" && q.length < 2 ? "Type at least 2 characters" : "No results"}</div>}
          {items.map((it, i) => (
            <div key={it.key} role="option" aria-selected={i === sel} className={"mrow" + (i === sel ? " sel" : "")} onMouseMove={() => setSel(i)} onClick={() => run(it)}>
              {it.kind === "file" ? <Badge path={it.path!} /> : it.kind === "sym" ? <span className="glyph">{GLYPH[it.sk ?? ""] ?? "•"}</span> : it.kind === "text" ? <Icon n="search" s={14} c="var(--fa)" /> : <Icon n="term" c="var(--blue)" />}
              <span className={"t" + (it.kind === "text" ? " mono" : "")}>{it.title}</span><span className="s">{it.sub}</span>{it.keys && <kbd>{label(it.keys)}</kbd>}
            </div>
          ))}
        </div>
        <div className="mfoot"><span><kbd>↑↓</kbd> navigate</span><span><kbd>⏎</kbd> open</span><span><kbd>⇥</kbd> next tab</span><span className="spacer" />
          {loading && <span>indexing…</span>}{tab === "text" && <span>{hits.length >= 300 ? "first 300 matches" : `${hits.length} matches`}</span>}
          <label className="incl"><input type="checkbox" checked={inc} onChange={(e) => setInc(e.target.checked)} />Include vendor &amp; ignored files</label></div>
      </div>
    </div>
  );
}

export function Switcher() {
  const { projects, activeId, setActive, setOverlay, addProject } = useStore();
  const [sel, setSel] = useState(Math.max(0, projects.findIndex((p) => p.id === activeId)));
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const open = async () => { setOverlay(null); const r = await api.pickFolder(); if (r) addProject(r); };
  const choose = (i: number) => { if (i === projects.length) return open(); setOverlay(null); setActive(projects[i].id); };
  return (
    <div className="scrim" onMouseDown={() => setOverlay(null)}>
      <div className="modal" ref={ref} tabIndex={0} role="dialog" aria-label="Switch project" onMouseDown={(e) => e.stopPropagation()} style={{ width: 640 }}
        onKeyDown={(e) => { if (e.key === "Escape") setOverlay(null); else if (e.key === "ArrowDown") setSel((s) => Math.min(s + 1, projects.length)); else if (e.key === "ArrowUp") setSel((s) => Math.max(s - 1, 0)); else if (e.key === "Enter") { e.preventDefault(); choose(sel); } else if (/^[1-9]$/.test(e.key) && +e.key <= projects.length) choose(+e.key - 1); }}>
        <div className="mhead"><span className="mtitle">Switch project</span><kbd>esc</kbd></div>
        <div className="mlist">
          {projects.map((p, i) => {
            const w = p.sessions.filter((s) => s.status === "working").length;
            return (
              <div key={p.id} className={"mrow tall" + (i === sel ? " sel" : "")} onMouseMove={() => setSel(i)} onClick={() => choose(i)}>
                <span className="dot lg" style={{ background: p.color }} />
                <div className="grow"><div className="t">{p.name}</div><div className="s">{p.root}</div></div>
                {w > 0 ? <span className="st clay"><span className="pulse" />Claude working</span> : p.id === activeId ? <span className="st green">Active</span> : <span className="st"><Icon n="moon" s={13} />Sleeping</span>}
                <kbd>{i + 1}</kbd>
              </div>
            );
          })}
          <div className={"mrow tall" + (sel === projects.length ? " sel" : "")} onMouseMove={() => setSel(projects.length)} onClick={open}><Icon n="plus" /><div className="grow"><div className="t">Open folder…</div></div></div>
        </div>
      </div>
    </div>
  );
}

export function CommitDialog({ p }: { p: Project }) {
  const { setOverlay, refreshGit, flash } = useStore();
  const [msg, setMsg] = useState(""); const [busy, setBusy] = useState(false);
  const go = async () => { if (!msg.trim()) return; setBusy(true); try { await api.gitCommit(p.root, msg.trim()); flash("Committed"); setOverlay(null); await refreshGit(p.id); } catch (e) { flash(String(e).slice(0, 120)); setBusy(false); } };
  return (
    <div className="scrim" onMouseDown={() => setOverlay(null)}>
      <div className="modal" role="dialog" aria-label="Commit" onMouseDown={(e) => e.stopPropagation()} style={{ width: 520 }}>
        <div className="mhead"><span className="mtitle">Commit {Object.keys(p.git).length} changed files</span></div>
        <div style={{ padding: 16, display: "flex", flexDirection: "column", gap: 12 }}>
          <textarea autoFocus aria-label="Commit message" className="msg" placeholder="Commit message" value={msg} onChange={(e) => setMsg(e.target.value)} onKeyDown={(e) => { if (e.key === "Escape") setOverlay(null); if (e.key === "Enter" && e.metaKey) { e.preventDefault(); go(); } }} />
          <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}><button className="ghost" onClick={() => setOverlay(null)}>Cancel</button><button className="primary" disabled={busy || !msg.trim()} onClick={go}>Commit all <kbd>⌘⏎</kbd></button></div>
        </div>
      </div>
    </div>
  );
}
