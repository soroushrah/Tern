import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { api } from "../lib/api";
import { copyText } from "../lib/clipboard";

/** Full-window popup used by diagrams, HTML/SVG previews and images (Esc or click outside closes it). */
export function Popup({ title, onClose, children, tools }: { title: string; onClose: () => void; children: React.ReactNode; tools?: React.ReactNode }) {
  useEffect(() => { const k = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); onClose(); } }; window.addEventListener("keydown", k, true); return () => window.removeEventListener("keydown", k, true); }, [onClose]);
  return createPortal(
    <div className="popscrim" onMouseDown={onClose}>
      <div className="popup" role="dialog" aria-label={title} onMouseDown={(e) => e.stopPropagation()}>
        <div className="pophead"><b>{title}</b><span className="spacer" />{tools}<button className="iconbtn" aria-label="Close preview" onClick={onClose}>✕</button></div>
        <div className="popbody">{children}</div>
      </div>
    </div>, document.body);
}

function Zoomable({ children }: { children: React.ReactNode }) {
  const [z, setZ] = useState(1);
  return <div className="zoomwrap"><div className="zbar"><button className="chip" aria-label="Zoom out" onClick={() => setZ(Math.max(0.3, z - 0.25))}>−</button><span>{Math.round(z * 100)}%</span><button className="chip" aria-label="Zoom in" onClick={() => setZ(z + 0.25)}>+</button><button className="chip" onClick={() => setZ(1)}>Reset</button></div><div className="zbody"><div style={{ transform: `scale(${z})`, transformOrigin: "0 0", width: "fit-content" }}>{children}</div></div></div>;
}

let mermaidP: Promise<typeof import("mermaid").default> | null = null;
let seq = 0;
/** Mermaid diagrams (flowchart, sequence, class, ER, gantt, …) drawn in the chat. Loaded only when the first one appears. */
export function Diagram({ code }: { code: string }) {
  const [svg, setSvg] = useState(""); const [err, setErr] = useState(""); const [big, setBig] = useState(false); const [src, setSrc] = useState(false);
  const theme = document.documentElement.dataset.theme === "light" ? "default" : "dark";
  useEffect(() => {
    let dead = false;
    mermaidP ??= import("mermaid").then((m) => m.default);
    mermaidP.then(async (mm) => {
      mm.initialize({ startOnLoad: false, theme: theme as "dark", securityLevel: "strict", fontFamily: "Inter Variable, system-ui, sans-serif" });
      try { const r = await mm.render("mmd" + ++seq, code.trim()); if (!dead) { setSvg(r.svg); setErr(""); } }
      catch (e) { if (!dead) setErr(String((e as Error).message ?? e).split("\n")[0]); document.getElementById("dmmd" + seq)?.remove(); }
    });
    return () => { dead = true; };
  }, [code, theme]);
  const body = svg ? <div className="mmd" dangerouslySetInnerHTML={{ __html: svg }} /> : err ? null : <div className="small">Drawing diagram…</div>;
  return (
    <div className="rich diagram" role="group" aria-label="Diagram">
      <div className="rhead"><span>diagram</span><span className="spacer" />
        {svg && <button className="cbcopy" onClick={() => setBig(true)}>Open larger</button>}
        {svg && <button className="cbcopy" aria-label="Copy SVG" onClick={() => copyText(svg)}>Copy SVG</button>}
        <button className="cbcopy" onClick={() => setSrc(!src)}>{src ? "Hide code" : "Code"}</button></div>
      {err && <div className="rerr">Could not draw this diagram: {err}</div>}
      {body}
      {(src || err) && <pre className="rsrc">{code}</pre>}
      {big && <Popup title="Diagram" onClose={() => setBig(false)}><Zoomable><div className="mmd" dangerouslySetInnerHTML={{ __html: svg }} /></Zoomable></Popup>}
    </div>
  );
}

/** HTML / SVG shown live in a sandboxed frame (scripts allowed, no access to Tern). */
export function Preview({ code, kind }: { code: string; kind: "html" | "svg" }) {
  const [big, setBig] = useState(false); const [src, setSrc] = useState(false);
  const doc = kind === "svg" ? `<body style="margin:0;display:grid;place-items:center;background:#fff">${code}</body>` : code;
  const frame = (h: string | number) => <iframe title={`${kind} preview`} sandbox="allow-scripts" srcDoc={doc} style={{ width: "100%", height: h, border: 0, background: "#fff", borderRadius: 8 }} />;
  return (
    <div className="rich preview" role="group" aria-label="Preview">
      <div className="rhead"><span>{kind} preview</span><span className="spacer" /><button className="cbcopy" onClick={() => setBig(true)}>Open larger</button><button className="cbcopy" onClick={() => setSrc(!src)}>{src ? "Hide code" : "Code"}</button><button className="cbcopy" onClick={() => copyText(code)}>Copy</button></div>
      {frame(280)}
      {src && <pre className="rsrc">{code}</pre>}
      {big && <Popup title={`${kind.toUpperCase()} preview`} onClose={() => setBig(false)}>{frame("100%")}</Popup>}
    </div>
  );
}

/** A picture (local file or URL) that opens in a popup. */
export function Picture({ src, alt }: { src: string; alt?: string }) {
  const [url, setUrl] = useState(/^(https?:|data:)/.test(src) ? src : ""); const [big, setBig] = useState(false); const [bad, setBad] = useState(false);
  useEffect(() => { if (!url) api.readImage(src).then(setUrl).catch(() => setBad(true)); }, [src, url]);
  if (bad) return <span className="small">[image {src.split("/").pop()} not found]</span>;
  return <>{url ? <img className="pic" src={url} alt={alt ?? src} onClick={() => setBig(true)} /> : <span className="small">Loading image…</span>}
    {big && <Popup title={alt || src.split("/").pop() || "Image"} onClose={() => setBig(false)}><Zoomable><img src={url} alt={alt ?? src} /></Zoomable></Popup>}</>;
}

const PREVIEWABLE = /\.(html?|svg|png|jpe?g|gif|webp|md|markdown)$/i;
export const canPreview = (p: string) => PREVIEWABLE.test(p);
/** Preview a file Claude wrote or read: web pages and SVG run, images show, Markdown renders. */
export function FilePreview({ path, onClose }: { path: string; onClose: () => void }) {
  const [text, setText] = useState<string | null>(null); const ref = useRef(false);
  const ext = /\.([a-z]+)$/i.exec(path)?.[1].toLowerCase() ?? "";
  const isImg = ["png", "jpg", "jpeg", "gif", "webp"].includes(ext);
  useEffect(() => { if (ref.current || isImg) return; ref.current = true; api.readFile(path).then(setText).catch(() => setText("(could not read the file)")); }, [path, isImg]);
  const name = path.split("/").pop() ?? path;
  return (
    <Popup title={name} onClose={onClose} tools={<button className="chip" onClick={() => { onClose(); import("../lib/store").then((m) => m.useStore.getState().openFile(path)); }}>Open in editor</button>}>
      {isImg ? <Zoomable><Picture src={path} /></Zoomable> : text === null ? <div className="small">Loading…</div>
        : ext === "svg" || ext.startsWith("htm") ? <iframe title={name} sandbox="allow-scripts" srcDoc={ext === "svg" ? `<body style="margin:0;display:grid;place-items:center;background:#fff">${text}</body>` : text} style={{ width: "100%", height: "100%", border: 0, background: "#fff" }} />
        : <pre className="rsrc">{text}</pre>}
    </Popup>
  );
}
