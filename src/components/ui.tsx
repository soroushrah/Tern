import { BADGES, kindOf } from "../lib/editor";
import { label } from "../lib/keymap";

const PATHS: Record<string, string> = {
  folder: "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
  chev: "m9 6 6 6-6 6", chevd: "m6 9 6 6 6-6", search: "M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zm9 16-3.5-3.5",
  branch: "M6 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM6 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM18 5.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM6 8.5v7M18 10.5c0 4-6 3-11.5 6",
  chat: "M5 5h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-6l-5 4v-4H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z",
  plus: "M12 5v14M5 12h14", check: "m5 12 5 5 9-10", x: "M6 6l12 12M18 6 6 18", up: "M12 19V5M6 11l6-6 6 6",
  diff: "M6 15.5V8a2 2 0 0 1 2-2h5M18 8.5V16a2 2 0 0 1-2 2h-5M6 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM18 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z",
  spark: "M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8zM18 15l.8 2.2L21 18l-2.2.8L18 21l-.8-2.2L15 18l2.2-.8z", stop: "M7 7h10v10H7z", play: "M7 4.5v15l12-7.5z", dockside: "M4 5h16v14H4zM14 5v14", expand: "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5", shrink: "M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5", dockbottom: "M4 5h16v14H4zM4 13h16", moon: "M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z", pencil: "M4 20h4L19 9l-4-4L4 16z",
  lock: "M7 11V8a5 5 0 0 1 10 0v3M5 11h14v9H5z", help: "M9.5 9a2.5 2.5 0 1 1 3.5 2.3c-.7.4-1 .9-1 1.7M12 17h.01M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z", list: "M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01", gear: "M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6zM12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M18.4 5.6l-2.1 2.1M7.7 16.3l-2.1 2.1",
  term: "M3 7a3 3 0 0 1 3-3h12a3 3 0 0 1 3 3v10a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3zM7 10l3 2.5L7 15M12 15h5",
};
export function Icon({ n, s = 16, c }: { n: string; s?: number; c?: string }) {
  return (
    <svg aria-hidden="true" width={s} height={s} viewBox="0 0 24 24" fill="none" stroke={c ?? "currentColor"} strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" style={{ flex: "none" }}>
      <path d={PATHS[n]} />
    </svg>
  );
}
export function Badge({ path, w = 22 }: { path: string; w?: number }) {
  const [l, c] = BADGES[kindOf(path)];
  return <span aria-hidden="true" className="badge" style={{ width: w, background: c + "26", color: c }}>{l}</span>;
}
export function Kbd({ k }: { k: string }) { return <kbd>{label(k)}</kbd>; }
export const base = (p: string) => p.slice(p.lastIndexOf("/") + 1);

/** The Claude Code mascot, drawn as pixel blocks (body, two eyes, arm stubs, four legs) in Claude's clay colour. */
export function ClaudeMark({ s = 18, dim }: { s?: number; dim?: boolean }) {
  const c = dim ? "currentColor" : "#d97757";
  return (
    <svg aria-hidden="true" width={s} height={s * 0.8} viewBox="0 0 20 16" style={{ flex: "none" }} shapeRendering="crispEdges">
      <path fill={c} d="M3 1h14v9H3zM1 4h2v3H1zM17 4h2v3h-2zM4 10h2v4H4zM8 10h2v4H8zM10 10h2v4h-2zM14 10h2v4h-2z" />
      <path fill="#1a1410" d="M6 4h2v2H6zM12 4h2v2h-2z" />
    </svg>
  );
}
