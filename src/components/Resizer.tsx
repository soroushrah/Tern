import { useRef } from "react";

/** Drag handle in the gap between panels. `onDrag` gets the pointer delta in px since the drag started. */
export function Resizer({ dir, onStart, onDrag }: { dir: "x" | "y"; onStart: () => number; onDrag: (start: number, delta: number) => void }) {
  const st = useRef<{ p: number; v: number } | null>(null);
  return (
    <div className={"resizer " + dir} role="separator" aria-orientation={dir === "x" ? "vertical" : "horizontal"}
      onPointerDown={(e) => { (e.target as HTMLElement).setPointerCapture(e.pointerId); st.current = { p: dir === "x" ? e.clientX : e.clientY, v: onStart() }; }}
      onPointerMove={(e) => { if (st.current) onDrag(st.current.v, (dir === "x" ? e.clientX : e.clientY) - st.current.p); }}
      onPointerUp={() => { st.current = null; }} />
  );
}
