import { EditorState, Extension, StateEffect, StateField, Range } from "@codemirror/state";
import { EditorView, Decoration, DecorationSet, keymap, lineNumbers, highlightActiveLine, highlightActiveLineGutter, drawSelection, dropCursor, rectangularSelection, crosshairCursor } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { bracketMatching, foldGutter, foldKeymap, indentOnInput, syntaxHighlighting, HighlightStyle } from "@codemirror/language";
import { closeBrackets, closeBracketsKeymap, autocompletion, completionKeymap } from "@codemirror/autocomplete";
import { highlightSelectionMatches, searchKeymap, search } from "@codemirror/search";
import { lintGutter } from "@codemirror/lint";
import { tags as t } from "@lezer/highlight";
import { php } from "@codemirror/lang-php";
import { javascript } from "@codemirror/lang-javascript";
import { python } from "@codemirror/lang-python";
import { rust } from "@codemirror/lang-rust";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { html } from "@codemirror/lang-html";
import { vue } from "@codemirror/lang-vue";
import { css } from "@codemirror/lang-css";
import { yaml } from "@codemirror/lang-yaml";
import { sql } from "@codemirror/lang-sql";
import { java } from "@codemirror/lang-java";
import { xml } from "@codemirror/lang-xml";
import { StreamLanguage } from "@codemirror/language";
import { kotlin } from "@codemirror/legacy-modes/mode/clike";
import { properties } from "@codemirror/legacy-modes/mode/properties";

export type Kind = "php" | "blade" | "ts" | "tsx" | "js" | "py" | "rs" | "json" | "md" | "env" | "yml" | "sql" | "toml" | "css" | "html" | "sh" | "lock" | "xml" | "vue" | "java" | "kt" | "props" | "file";

export function kindOf(path: string): Kind {
  const n = path.slice(path.lastIndexOf("/") + 1).toLowerCase();
  if (n.endsWith(".blade.php")) return "blade";
  if (n === ".env" || n.startsWith(".env.")) return "env";
  if (n.endsWith(".lock") || n === "package-lock.json") return "lock";
  const ext = n.includes(".") ? n.slice(n.lastIndexOf(".") + 1) : "";
  const map: Record<string, Kind> = { php: "php", ts: "ts", tsx: "tsx", js: "js", jsx: "js", mjs: "js", py: "py", rs: "rs", json: "json", md: "md", yml: "yml", yaml: "yml", sql: "sql", toml: "toml", css: "css", html: "html", sh: "sh", zsh: "sh", xml: "xml", vue: "vue", java: "java", kt: "kt", kts: "kt", gradle: "kt", properties: "props" };
  return map[ext] ?? "file";
}

export const BADGES: Record<Kind, [string, string]> = {
  php: ["PHP", "#8d97e0"], blade: ["BLD", "#f08aa0"], ts: ["TS", "#6fa8ff"], tsx: ["TSX", "#5fd3d0"], js: ["JS", "#f2c76d"],
  py: ["PY", "#f2c76d"], rs: ["RS", "#e08a63"], json: ["{ }", "#f2b66d"], md: ["MD", "#98a0b0"], env: ["ENV", "#8fd19e"],
  yml: ["YML", "#b794f6"], sql: ["SQL", "#5fd3d0"], toml: ["TML", "#e08a63"], css: ["CSS", "#b794f6"], html: ["HTM", "#f08aa0"],
  sh: ["SH", "#8fd19e"], lock: ["LCK", "#7f8796"], xml: ["XML", "#f2b66d"], java: ["JVA", "#e08a63"], kt: ["KT", "#b794f6"], props: ["PRP", "#8fd19e"], vue: ["VUE", "#5fcf9a"], file: ["TXT", "#7f8796"],
};

export function languageFor(kind: Kind): Extension[] {
  switch (kind) {
    case "php": return [php()];
    case "blade": case "html": case "xml": return [html()];
    case "vue": return [vue()];
    case "java": return [java()];
    case "kt": return [StreamLanguage.define(kotlin)];
    case "props": return [StreamLanguage.define(properties)];
    case "xml": return [xml()];
    case "ts": return [javascript({ typescript: true })];
    case "tsx": return [javascript({ typescript: true, jsx: true })];
    case "js": return [javascript({ jsx: true })];
    case "py": return [python()];
    case "rs": return [rust()];
    case "json": return [json()];
    case "md": return [markdown()];
    case "css": return [css()];
    case "yml": return [yaml()];
    case "sql": return [sql()];
    default: return [];
  }
}

export const ternTheme = EditorView.theme({
  "&": { height: "100%", color: "var(--tx)", backgroundColor: "var(--island)", fontSize: "var(--code-size, 13px)" },
  ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "1.7", overflow: "auto" },
  ".cm-content": { caretColor: "var(--blue)", padding: "4px 0" },
  ".cm-cursor": { borderLeftColor: "var(--blue)", borderLeftWidth: "2px" },
  "&.cm-focused": { outline: "none" },
  ".cm-gutters": { backgroundColor: "var(--island)", color: "var(--fa)", border: "none" },
  ".cm-activeLine": { backgroundColor: "var(--hover)" },
  ".cm-activeLineGutter": { backgroundColor: "var(--hover)", color: "var(--tx)" },
  ".cm-selectionBackground, &.cm-focused .cm-selectionBackground, ::selection": { backgroundColor: "var(--sel) !important" },
  ".cm-selectionMatch": { backgroundColor: "var(--sel-soft)" },
  ".cm-matchingBracket": { backgroundColor: "var(--sel)", outline: "none" },
  ".cm-tooltip": { backgroundColor: "var(--island2)", color: "var(--tx)", border: "1px solid var(--bd2)", borderRadius: "10px", overflow: "hidden" },
  ".cm-tooltip-autocomplete ul li[aria-selected]": { backgroundColor: "var(--sel)", color: "var(--tx)" },
  ".cm-tooltip.cm-tooltip-lint": { padding: "4px 2px" },
  ".cm-panels": { backgroundColor: "var(--island2)", color: "var(--tx)", borderTop: "1px solid var(--bd2)" },
  ".cm-panels input, .cm-panels button": { fontFamily: "var(--sans)" },
  ".cm-searchMatch": { backgroundColor: "var(--amber-soft)" },
  ".cm-diagnostic-error": { borderLeft: "3px solid var(--red)" },
  ".cm-diagnostic-warning": { borderLeft: "3px solid var(--amber)" },
  ".cm-lintRange-error": { backgroundImage: "none", textDecoration: "underline wavy var(--red)", textUnderlineOffset: "3px" },
  ".cm-lintRange-warning": { backgroundImage: "none", textDecoration: "underline wavy var(--amber)", textUnderlineOffset: "3px" },
  ".cm-mergeView, .cm-mergeViewEditors": { height: "100%" },
  ".cm-changedLine": { backgroundColor: "var(--add-bg) !important" },
  ".cm-deletedChunk": { backgroundColor: "var(--del-bg)" },
  ".cm-changedText": { background: "var(--add-text) !important" },
}, { dark: true });

export const ternHighlight = HighlightStyle.define([
  { tag: [t.keyword, t.operatorKeyword, t.modifier, t.controlKeyword, t.definitionKeyword], color: "var(--syn-kw)" },
  { tag: [t.string, t.special(t.string), t.regexp], color: "var(--syn-str)" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "var(--syn-num)" },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.macroName], color: "var(--syn-fn)" },
  { tag: [t.typeName, t.className, t.namespace], color: "var(--syn-type)" },
  { tag: [t.propertyName, t.attributeName], color: "var(--syn-prop)" },
  { tag: [t.variableName], color: "var(--tx)" },
  { tag: [t.comment, t.docComment], color: "var(--syn-cmt)", fontStyle: "italic" },
  { tag: [t.tagName, t.angleBracket], color: "var(--syn-tag)" },
  { tag: [t.meta, t.annotation], color: "var(--syn-meta)" },
  { tag: [t.operator, t.punctuation], color: "var(--syn-op)" },
  { tag: t.heading, color: "var(--syn-fn)", fontWeight: "600" },
  { tag: t.link, color: "var(--syn-fn)", textDecoration: "underline" },
]);

// ⌘-click (Ctrl-click elsewhere) on a symbol = Go to Declaration, with a link-style underline while ⌘ is held.
export const navHook: { run?: (v: EditorView) => void } = {};
const setLink = StateEffect.define<{ from: number; to: number } | null>();
const linkField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(d, tr) {
    for (const ef of tr.effects) if (ef.is(setLink)) return ef.value ? Decoration.set([Decoration.mark({ class: "cm-cmdlink" }).range(ef.value.from, ef.value.to)] as Range<Decoration>[]) : Decoration.none;
    return tr.docChanged ? Decoration.none : d;
  },
  provide: (f) => EditorView.decorations.from(f),
});
const wordAtMouse = (v: EditorView, e: MouseEvent) => {
  const pos = v.posAtCoords({ x: e.clientX, y: e.clientY }); if (pos == null) return null;
  const w = v.state.wordAt(pos); return w ? { pos, from: w.from, to: w.to } : null;
};
const cmdClick = [linkField, EditorView.domEventHandlers({
  mousemove(e, v) {
    const w = e.metaKey ? wordAtMouse(v, e) : null;
    const cur = v.state.field(linkField);
    if (!w && cur.size) v.dispatch({ effects: setLink.of(null) });
    else if (w) v.dispatch({ effects: setLink.of({ from: w.from, to: w.to }) });
  },
  mouseleave(_e, v) { if (v.state.field(linkField).size) v.dispatch({ effects: setLink.of(null) }); },
  keyup(e, v) { if (e.key === "Meta" && v.state.field(linkField).size) v.dispatch({ effects: setLink.of(null) }); },
  mousedown(e, v) {
    if (!e.metaKey || e.button !== 0) return false;
    const w = wordAtMouse(v, e); if (!w) return false;
    e.preventDefault();
    v.dispatch({ selection: { anchor: w.pos }, effects: setLink.of(null) });
    navHook.run?.(v);
    return true;
  },
})];

export function baseExtensions(): Extension[] {
  return [
    ternTheme, syntaxHighlighting(ternHighlight), cmdClick, search({ top: true }),
    lineNumbers(), foldGutter(), lintGutter(), highlightActiveLine(), highlightActiveLineGutter(), drawSelection(), dropCursor(),
    rectangularSelection(), crosshairCursor(), history(), indentOnInput(), bracketMatching(), closeBrackets(),
    autocompletion(), highlightSelectionMatches(), EditorState.allowMultipleSelections.of(true),
    EditorState.tabSize.of(4),
    keymap.of([...closeBracketsKeymap, ...defaultKeymap, ...searchKeymap, ...historyKeymap, ...foldKeymap, ...completionKeymap, indentWithTab]),
  ];
}
