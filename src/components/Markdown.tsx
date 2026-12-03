import { useEffect, useRef, useState } from "react";
import { useStore, cwdOf } from "../lib/store";
import { copyText } from "../lib/clipboard";
import { api } from "../lib/api";
import { Diagram, Preview, Picture } from "./Rich";

const EXT = "php|ts|tsx|js|jsx|mjs|py|rs|json|md|css|scss|html|vue|yml|yaml|toml|sql|sh|lock|blade|txt|env|xml|go|java|rb|c|h|cpp|swift|kt";
const FILE_BODY = `(?:\\.{0,2}/)?(?:[\\w@.+-]+/)*[\\w@.+-]+\\.(?:${EXT})(?::\\d+(?::\\d+)?)?`;
const FILE_ONLY = new RegExp(`^${FILE_BODY}$`);
/** Open a path Claude mentioned ("app/Foo.php", "src/a.ts:42", absolute paths) in Tern's editor. */
export function resolveMention(raw: string): string | null {
  const st = useStore.getState(); const proj = st.projects.find((x) => x.id === st.activeId); if (!proj) return null;
  const path = (/^(.*?)(?::\d+(?::\d+)?)?$/.exec(raw)![1]).replace(/^\.\//, "");
  return path.startsWith("/") ? path : `${cwdOf(proj, proj.sessions.find((x) => x.id === proj.activeSession))}/${path}`;
}
export function openMention(raw: string) {
  const st = useStore.getState(); const proj = st.projects.find((x) => x.id === st.activeId); if (!proj) return;
  const m = /^(.*?)(?::(\d+)(?::(\d+))?)?$/.exec(raw)!;
  let path = m[1].replace(/^\.\//, "");
  if (!path.startsWith("/")) path = `${cwdOf(proj, proj.sessions.find((x) => x.id === proj.activeSession))}/${path}`; // relative to where Claude ran
  st.openFile(path, m[2] ? { line: Number(m[2]), col: m[3] ? Number(m[3]) : undefined } : undefined);
}
function FileLink({ path, code }: { path: string; code?: boolean }) {
  const inner = code ? <code>{path}</code> : path;
  return <a href="#" className="lnk file" title="Open in Tern" onClick={(e) => { e.preventDefault(); openMention(path); }}>{inner}</a>;
}
const TOKEN = new RegExp(`(\\*\\*[^*\\n]+\\*\\*|\`[^\`]+\`|\\[[^\\]]+\\]\\(https?:\\/\\/[^)\\s]+\\)|https?:\\/\\/[^\\s<>"'\`]+|${FILE_BODY})`);

function Link({ href, children }: { href: string; children: React.ReactNode }) {
  return <a href={href} className="lnk" onClick={(e) => { e.preventDefault(); api.openUrl(href); }}>{children}</a>;
}
function inline(para: string) {
  return para.split(TOKEN).map((s, k) => {
    if (s.startsWith("`") && s.endsWith("`") && s.length > 2) {
      const inner = s.slice(1, -1);
      return FILE_ONLY.test(inner) && (inner.includes("/") || /\.[a-z]+$/i.test(inner)) ? <FileLink key={k} path={inner} code /> : <code key={k}>{inner}</code>;
    }
    if (/^\*\*[^*]+\*\*$/.test(s)) return <strong key={k}>{s.slice(2, -2)}</strong>;
    const md = /^\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)$/.exec(s);
    if (md) return <Link key={k} href={md[2]}>{md[1]}</Link>;
    if (/^https?:\/\//.test(s)) { const m = /[.,;:!?)\]]+$/.exec(s); const url = m ? s.slice(0, -m[0].length) : s; return <span key={k}><Link href={url}>{url}</Link>{m ? m[0] : ""}</span>; }
    if (s && FILE_ONLY.test(s)) return <FileLink key={k} path={s} />;
    return s;
  });
}


const cells = (l: string) => l.trim().replace(/^\||\|$/g, "").split("|").map((c) => c.trim());
function Table({ lines }: { lines: string[] }) {
  const head = cells(lines[0]); const al = cells(lines[1]).map((c) => (/^:-+:$/.test(c) ? "center" : /-:$/.test(c) ? "right" : "left") as "left");
  return (
    <div className="mdtable"><table><thead><tr>{head.map((h, i) => <th key={i} style={{ textAlign: al[i] }}>{inline(h)}</th>)}</tr></thead>
      <tbody>{lines.slice(2).map((r, i) => <tr key={i}>{cells(r).map((c, j) => <td key={j} style={{ textAlign: al[j] }}>{inline(c)}</td>)}</tr>)}</tbody></table></div>
  );
}

const KW = new Set("abstract as async await break case catch class const continue declare def default do echo else elif enum export extends false final finally fn for foreach from function if implements import in interface is let match namespace new none null nil private protected public pub readonly return self static struct super switch this throw true try type use var while with yield use mod impl trait mut match where fi then esac done".split(" "));
const TOK = /(\/\/[^\n]*|#[^\n]*|\/\*[\s\S]*?\*\/|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`(?:[^`\\]|\\.)*`|\b\d[\d._]*\b|\$?[A-Za-z_][\w]*)/g;
/** Small dependency-free syntax colouring for code in replies (strings, comments, numbers, keywords, types). */
export function highlight(code: string, lang: string): React.ReactNode[] {
  if (["diff", "text", "result", "error", "input", "bash"].includes(lang) && lang !== "bash") return [code];
  const out: React.ReactNode[] = []; let last = 0; let k = 0; let m: RegExpExecArray | null;
  TOK.lastIndex = 0;
  while ((m = TOK.exec(code))) {
    const t = m[0]; if (m.index > last) out.push(code.slice(last, m.index));
    const cls = /^(\/\/|\/\*)/.test(t) || (t[0] === "#" && lang !== "css" && !/^#[0-9a-f]{3,8}$/i.test(t)) ? "tc" : /^["'`]/.test(t) ? "ts" : /^\d/.test(t) ? "tn" : KW.has(t) ? "tk" : /^[A-Z]/.test(t) ? "tt" : "";
    out.push(cls ? <span key={k++} className={"hl-" + cls}>{t}</span> : t); last = m.index + t.length;
  }
  if (last < code.length) out.push(code.slice(last));
  return out;
}
export function CodeBlock({ lang, code, live }: { lang: string; code: string; live?: boolean }) {
  const [ok, setOk] = useState(false);
  if (!live) { if (lang === "mermaid") return <Diagram code={code} />; if (lang === "svg" || (lang === "html" && /<\/(html|body|div|svg|canvas|script)>/i.test(code))) return <Preview code={code} kind={lang === "svg" ? "svg" : "html"} />; }
  const diff = lang === "diff";
  return (
    <div className="codeblk">
      <div className="cbh"><span>{lang || "text"}</span><button className="cbcopy" aria-label="Copy code" onClick={() => copyText(code).then(() => { setOk(true); setTimeout(() => setOk(false), 1200); })}>{ok ? "Copied" : "Copy"}</button></div>
      <pre>{diff ? code.split("\n").map((l, i) => <span key={i} className={l.startsWith("+") ? "dadd" : l.startsWith("-") ? "ddel" : ""}>{l + "\n"}</span>) : highlight(code, lang)}</pre>
    </div>
  );
}
function Para({ text }: { text: string }) {
  const lines = text.split("\n");
  const h = /^(#{1,4})\s+(.*)$/.exec(lines[0]);
  if (h && lines.length === 1) return <p className={"h h" + h[1].length}>{inline(h[2])}</p>;
  const im = lines.length === 1 ? /^!\[([^\]]*)\]\(([^)\s]+)\)$/.exec(lines[0].trim()) : null;
  if (im) return <Picture src={im[2].startsWith("/") || /^(https?:|data:)/.test(im[2]) ? im[2] : (resolveMention(im[2]) ?? im[2])} alt={im[1]} />;
  if (lines.length === 1 && /^\s*([-*_])\1{2,}\s*$/.test(lines[0])) return <hr />;
  if (lines.length >= 2 && lines[0].includes("|") && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(lines[1])) return <Table lines={lines} />;
  if (lines.every((l) => /^\s*>/.test(l))) return <blockquote>{lines.map((l, i) => <div key={i}>{inline(l.replace(/^\s*>\s?/, ""))}</div>)}</blockquote>;
  if (lines.every((l) => /^\s*[-*]\s+/.test(l))) return <ul>{lines.map((l, i) => <li key={i} style={{ marginLeft: Math.floor((l.match(/^\s*/)![0].length) / 2) * 14 }}>{inline(l.replace(/^\s*[-*]\s+/, ""))}</li>)}</ul>;
  if (lines.every((l) => /^\s*\d+[.)]\s+/.test(l))) return <ol>{lines.map((l, i) => <li key={i}>{inline(l.replace(/^\s*\d+[.)]\s+/, ""))}</li>)}</ol>;
  return <p>{lines.map((l, i) => <span key={i}>{i > 0 && <br />}{inline(l)}</span>)}</p>;
}
/** Reveals streamed text smoothly: the API delivers it in bursts, this paces it so it reads as typing. Catches up fast when far behind. */
function useTypewriter(text: string, streaming?: boolean): string {
  const [n, setN] = useState(streaming ? 0 : text.length);
  const wasStreaming = useRef(!!streaming); if (streaming) wasStreaming.current = true;
  const target = useRef(text.length); target.current = text.length;
  useEffect(() => {
    if (!wasStreaming.current || n >= text.length) return;
    let raf = 0;
    const step = () => { setN((c) => { const back = target.current - c; if (back <= 0) return c; return Math.min(target.current, c + Math.max(1, Math.ceil(back / 7))); }); raf = requestAnimationFrame(step); };
    raf = requestAnimationFrame(step); return () => cancelAnimationFrame(raf);
  }, [text.length > n, wasStreaming.current]); // eslint-disable-line react-hooks/exhaustive-deps
  return wasStreaming.current ? text.slice(0, Math.min(n, text.length)) : text;
}
export function Rich({ text: full, streaming }: { text: string; streaming?: boolean }) {
  const text = useTypewriter(full, streaming);
  const typing = !!streaming || text.length < full.length;
  const parts = text.split(/```/);
  return (
    <div className={"ai" + (typing ? " streaming" : "")}>
      {parts.map((b, i) => {
        if (i % 2 === 0) return b.split(/\n{2,}/).filter((x) => x.trim()).map((para, j) => <Para key={`${i}-${j}`} text={para} />);
        const nl = b.indexOf("\n"); const lang = nl >= 0 ? b.slice(0, nl).trim() : ""; const code = (nl >= 0 ? b.slice(nl + 1) : b).replace(/\n$/, "");
        const open = typing && i === parts.length - 1 && parts.length % 2 === 0; // unterminated fence while streaming
        return <CodeBlock key={i} lang={lang} live={typing && i === parts.length - 1} code={code + (open ? "▍" : "")} />;
      })}
    </div>
  );
}
