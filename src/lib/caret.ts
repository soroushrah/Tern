/** Caret positions for selecting chat text with the mouse.
 *
 *  WebKit (Tern's WKWebView) answers `caretRangeFromPoint` for a point in empty space (the margins of the centred chat
 *  column, gaps between messages, beside cards) with an element boundary, often the start of the chat. A selection
 *  anchored there covers everything above. `caretNear` instead returns a spot in the line of real text nearest to the
 *  point, the way a text editor does. */

export type Caret = { node: Text; offset: number };

type Doc = Document & {
  caretRangeFromPoint?: (x: number, y: number) => Range | null;
  caretPositionFromPoint?: (x: number, y: number) => { offsetNode: Node; offset: number } | null;
};

/** What the browser itself says is at (x, y), as a text position, or null. */
function rawCaret(x: number, y: number): Caret | null {
  const d = document as Doc;
  if (d.caretRangeFromPoint) {
    const r = d.caretRangeFromPoint(x, y);
    return r && r.startContainer.nodeType === Node.TEXT_NODE ? { node: r.startContainer as Text, offset: r.startOffset } : null;
  }
  const p = d.caretPositionFromPoint?.(x, y);
  return p && p.offsetNode.nodeType === Node.TEXT_NODE ? { node: p.offsetNode as Text, offset: p.offset } : null;
}

const SKIP = "button, [role=button], input, textarea, select, .tolatest, .jump";
/** Real chat text: inside root, not empty, and not a control's label. */
const usable = (root: HTMLElement, c: Caret) => root.contains(c.node) && c.node.length > 0 && !c.node.parentElement?.closest(SKIP);

/** True when (x, y) is on a character of `root`'s text (not just beside it). Then the browser's own behaviour is right. */
export function onText(root: HTMLElement, x: number, y: number): boolean {
  const c = rawCaret(x, y); if (!c || !usable(root, c)) return false;
  const g = document.createRange(); const n = c.node, o = c.offset;
  g.setStart(n, Math.max(0, Math.min(o, n.length - 1))); g.setEnd(n, Math.min(n.length, Math.max(o, 1)));
  const b = g.getBoundingClientRect();
  return x >= b.left - 6 && x <= b.right + 6 && y >= b.top - 2 && y <= b.bottom + 2;
}

const gap = (lo: number, hi: number, v: number) => Math.max(0, lo - v, v - hi);

/** The caret in the visible line of text in `root` nearest to (x, y): vertically nearest first, then horizontally.
 *  Left of a line gives its start, right of it its end, a gap the closest line. Null only when there is no text. */
export function caretNear(root: HTMLElement, x: number, y: number): Caret | null {
  if (onText(root, x, y)) return rawCaret(x, y);
  type Best = { node: Text; r: DOMRect; dy: number; dx: number }; let best: Best | null = null;
  const range = document.createRange();
  const scan = (top: Element) => {
    const walker = document.createTreeWalker(top, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode(n) {
        if (n.nodeType === Node.ELEMENT_NODE) {
          // never snap to a control's label (Copy, Retry, the floating "↓ Latest" button…)
          if ((n as Element).matches(SKIP)) return NodeFilter.FILTER_REJECT;
          // skip whole subtrees that are farther away vertically than the best line found so far
          const r = (n as Element).getBoundingClientRect();
          if (best && (r.width || r.height) && gap(r.top, r.bottom, y) > best.dy) return NodeFilter.FILTER_REJECT;
          return NodeFilter.FILTER_SKIP;
        }
        return /\S/.test((n as Text).data) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_SKIP;
      },
    });
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      range.selectNodeContents(n);
      for (const r of Array.from(range.getClientRects())) {
        if (r.width < 1 || r.height < 1) continue;
        const dy = gap(r.top, r.bottom, y), dx = gap(r.left, r.right, x);
        if (!best || dy < best.dy || (dy === best.dy && dx < best.dx)) best = { node: n as Text, r, dy, dx };
      }
    }
  };
  // look in the message nearest the point first, so the full pass can skip the rest of a long chat
  let near: Element | null = null, nd = Infinity;
  for (const ch of Array.from(root.children)) { if (ch.matches(SKIP)) continue; const r = ch.getBoundingClientRect(); const g = gap(r.top, r.bottom, y); if ((r.width || r.height) && g < nd) { nd = g; near = ch; } }
  if (near) scan(near);
  scan(root);
  const b = best as Best | null; if (!b) return null;
  const { node, r } = b;
  const c = rawCaret(Math.min(r.right - 0.5, Math.max(r.left + 0.5, x)), (r.top + r.bottom) / 2);
  if (c && usable(root, c)) return c; // (a floating button over the line would answer instead: then compute it)
  return { node, offset: x <= (r.left + r.right) / 2 ? 0 : node.length };
}
