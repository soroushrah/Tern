/** Copy text to the system clipboard (navigator.clipboard, with an execCommand fallback for WKWebView quirks). */
export async function copyText(t: string): Promise<boolean> {
  if (!t) return false;
  try { await navigator.clipboard.writeText(t); return true; }
  catch {
    const ta = document.createElement("textarea");
    ta.value = t; ta.style.cssText = "position:fixed;opacity:0;pointer-events:none";
    document.body.appendChild(ta); ta.select();
    const ok = document.execCommand("copy"); ta.remove(); return ok;
  }
}
/** Selected text as the author wrote it: paragraphs/code keep their breaks, screen wrapping adds none. */
export function selectedText(within: Element): string {
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed || !sel.anchorNode || !within.contains(sel.anchorNode)) return "";
  return sel.toString().replace(/\u00a0/g, " ").replace(/[ \t]+\n/g, "\n").trim();
}
