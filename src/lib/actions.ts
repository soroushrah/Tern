import { EditorSelection } from "@codemirror/state";
import { copyLineDown, moveLineDown, moveLineUp, selectParentSyntax, simplifySelection, toggleComment, deleteLine } from "@codemirror/commands";
import { foldCode, unfoldCode } from "@codemirror/language";
import { openSearchPanel, closeSearchPanel, searchPanelOpen, selectNextOccurrence, gotoLine } from "@codemirror/search";
import { startCompletion } from "@codemirror/autocomplete";
import { nextDiagnostic, previousDiagnostic } from "@codemirror/lint";
import { jumpToDefinition, jumpToImplementation, findReferences, renameSymbol, showSignatureHelp } from "@codemirror/lsp-client";
import { useStore, viewRef } from "./store";
import { api } from "./api";
import { navHook } from "./editor";

type Cmd = (v: NonNullable<typeof viewRef.view>) => unknown;
const joinLines: Cmd = (v) => {
  const { state } = v; const changes: { from: number; to: number; insert: string }[] = [];
  for (const r of state.selection.ranges) {
    const l = state.doc.lineAt(r.from); const last = r.empty ? l.number : state.doc.lineAt(r.to).number;
    for (let n = l.number; n <= Math.max(last, l.number) && n < state.doc.lines; n++) {
      const a = state.doc.line(n), b = state.doc.line(n + 1);
      changes.push({ from: a.to, to: b.from + (b.text.length - b.text.trimStart().length), insert: " " });
      if (r.empty) break;
    }
  }
  if (changes.length) v.dispatch({ changes, selection: EditorSelection.create(state.selection.ranges.map((r) => r)) });
};
// LSP commands return false when the file has no language server attached.
function lsp(v: NonNullable<typeof viewRef.view>, cmd: (v: NonNullable<typeof viewRef.view>) => boolean) {
  if (!cmd(v)) useStore.getState().flash("No language server for this file (see Settings ⌘,)");
}
const EDITOR: Record<string, Cmd> = {
  Find: (v) => openSearchPanel(v), Replace: (v) => openSearchPanel(v), GotoLine: (v) => gotoLine(v),
  CommentByLineComment: (v) => toggleComment(v), EditorDuplicate: (v) => copyLineDown(v), EditorDeleteLine: (v) => deleteLine(v),
  EditorSelectWord: (v) => selectParentSyntax(v), EditorUnSelectWord: (v) => simplifySelection(v),
  SelectNextOccurrence: (v) => selectNextOccurrence(v), MoveLineUp: (v) => moveLineUp(v), MoveLineDown: (v) => moveLineDown(v),
  MoveStatementUp: (v) => moveLineUp(v), MoveStatementDown: (v) => moveLineDown(v),
  GotoDeclaration: (v) => lsp(v, jumpToDefinition), GotoImplementation: (v) => lsp(v, jumpToImplementation),
  FindUsages: (v) => lsp(v, findReferences), RenameElement: (v) => lsp(v, renameSymbol), ParameterInfo: (v) => lsp(v, showSignatureHelp),
  CodeCompletion: (v) => startCompletion(v), GotoNextError: (v) => nextDiagnostic(v), GotoPreviousError: (v) => previousDiagnostic(v),
  EditorJoinLines: joinLines, CollapseRegion: (v) => foldCode(v), ExpandRegion: (v) => unfoldCode(v),
};

/** Plain show/hide used by the rail icon and the close button (the ⌘` shortcut has its own focus-aware logic). */
export function setClaude(open: boolean) {
  useStore.setState({ showClaude: open });
  if (open) setTimeout(() => document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Claude"]')?.focus(), 80);
  else setTimeout(() => viewRef.view?.focus(), 30);
}

// ⌘-click: ask the language server; with none attached, fall back to Tern's own symbol index.
async function gotoDefinitionAt(v: NonNullable<typeof viewRef.view>) {
  if (jumpToDefinition(v)) return;
  const st = useStore.getState(); const p = st.projects.find((x) => x.id === st.activeId); if (!p) return;
  const w = v.state.wordAt(v.state.selection.main.head); if (!w) return;
  const word = v.state.sliceDoc(w.from, w.to);
  const hits = (await api.indexSymbols(p.root, false)).filter((s) => s.name === word);
  if (hits.length === 1) st.openFile(hits[0].path, { line: hits[0].line });
  else if (hits.length > 1) st.setOverlay("search", "symbols", word);
  else st.flash(`No declaration found for “${word}”`);
}
navHook.run = (v) => { void gotoDefinitionAt(v); };

// Esc closes the find box and the go-to-line box from wherever focus is (the dialogs only listen while focus is inside them).
if (typeof window !== "undefined") window.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.metaKey || e.ctrlKey || e.altKey || document.querySelector(".scrim")) return;
  const v = viewRef.view; if (!v) return;
  const goto = document.querySelector<HTMLButtonElement>(".cm-goto-line .cm-dialog-close");
  if (goto) { e.preventDefault(); goto.click(); v.focus(); }
  else if (searchPanelOpen(v.state)) { e.preventDefault(); closeSearchPanel(v); v.focus(); }
}, true);

/** Put text into the focused Claude pane's message box (opening Claude if needed) and focus it. */
export function askClaude(text: string) {
  const st = useStore.getState(); const p = st.projects.find((x) => x.id === st.activeId); if (!p) return;
  let sid = p.activeSession ?? p.sessions[0]?.id; if (!sid) sid = st.newSession();
  const key = sid + "@" + p.id; const cur = useStore.getState().drafts[key] ?? "";
  st.setDraft(key, (cur ? cur.replace(/\s*$/, "\n") : "") + text);
  useStore.setState({ showClaude: true });
  setTimeout(() => { const b = document.querySelector<HTMLTextAreaElement>(".pane.focus textarea[aria-label='Ask Claude']") ?? document.querySelector<HTMLTextAreaElement>("textarea[aria-label='Ask Claude']"); b?.focus(); b?.setSelectionRange(b.value.length, b.value.length); }, 80);
}
/** A reference to the editor selection: `@file#Lx-y` plus the code itself (short selections), so it works without relying on the reference syntax. */
export function selectionRef(): string | null {
  const st = useStore.getState(); const p = st.projects.find((x) => x.id === st.activeId); const v = viewRef.view;
  if (!p?.active || !v) return null;
  const { from, to } = v.state.selection.main;
  const l1 = v.state.doc.lineAt(from).number, l2 = v.state.doc.lineAt(to).number;
  const rel = p.active.startsWith(p.root + "/") ? p.active.slice(p.root.length + 1) : p.active;
  if (from === to) return `@${rel} `;
  const code = v.state.sliceDoc(from, to);
  return `@${rel}#L${l1}${l2 > l1 ? "-" + l2 : ""}${l2 - l1 < 60 ? "\n```\n" + code + "\n```\n" : " "}`;
}

export function runAction(id: string): boolean {
  const st = useStore.getState();
  const p = st.projects.find((x) => x.id === st.activeId);
  // ⌘F while you are in the Claude chat (or no file is open) searches the conversation instead of a file
  if (id === "Find" && (document.activeElement?.closest(".clipane") || st.center === "cli")) { window.dispatchEvent(new Event("tern:cli-find")); return true; } // the Claude CLI view's search
  if (id === "Find" && (document.activeElement?.closest(".pane") || (st.showClaude && (!viewRef.view || st.center !== "editor")))) { window.dispatchEvent(new Event("tern:chat-find")); return true; }
  const e = EDITOR[id];
  if (e) {
    if (viewRef.view && st.center === "editor") {
      e(viewRef.view);
      // Find/Replace put focus in the search box; refocusing the editor here would send typing into the file.
      if (id !== "Find" && id !== "Replace" && id !== "GotoLine") viewRef.view.focus();
    }
    return true;
  }
  switch (id) {
    case "SearchEverywhere": st.setOverlay("search", "all"); break;
    case "GotoFile": st.setOverlay("search", "files"); break;
    case "GotoClass": st.setOverlay("search", "classes"); break;
    case "RecentFiles": st.setOverlay("search", "recent"); break;
    case "GotoAction": st.setOverlay("search", "actions"); break;
    case "SaveAll": st.save(); break;
    case "CloseContent": if (p?.active) st.closeTab(p.active); break;
    case "PreviousTab": case "NextTab": {
      if (!p || p.tabs.length < 2) break;
      const i = p.tabs.findIndex((t) => t.path === p.active);
      const n = (i + (id === "NextTab" ? 1 : -1) + p.tabs.length) % p.tabs.length;
      st.openFile(p.tabs[n].path); break;
    }
    case "ActivateProjectToolWindow": useStore.setState({ showTree: !st.showTree }); break;
    case "Tern.ToggleClaude": {
      const box = () => document.querySelector<HTMLTextAreaElement>('textarea[aria-label="Ask Claude"]');
      const inClaude = !!document.activeElement?.closest(".island.claude");
      if (!st.showClaude) { useStore.setState({ showClaude: true }); setTimeout(() => box()?.focus(), 80); }
      else if (!inClaude) box()?.focus();            // open but focus is elsewhere: jump into it
      else { useStore.setState({ showClaude: false }); setTimeout(() => viewRef.view?.focus(), 30); } // focused: hide, back to the editor
      break;
    }
    case "Tern.SendToClaude": { const r = selectionRef(); if (r) askClaude(r); break; }
    case "Tern.AgentMode": { const enter = st.showTree || !st.showClaude; useStore.setState({ showTree: !enter, showClaude: true }); st.setLayout({ claudeMax: enter }); break; }
    case "Tern.NewWorktreeSession": void st.newWorktreeSession(); useStore.setState({ showClaude: true }); break;
    case "Tern.Run": st.setOverlay("run"); break;
    case "Tern.NewSession": st.newSession(); break;
    case "Tern.SwitchProject": st.setOverlay("switcher"); break;
    case "Tern.ReviewChanges": st.setCenter(st.center === "review" ? "editor" : "review"); break;
    case "FindInPath": {
      // Like PhpStorm: with a folder selected in the Project tree, search only inside it; otherwise the whole project.
      const inTree = !!document.activeElement?.closest(".treebody");
      const v = viewRef.view; const sel = v && !inTree ? v.state.sliceDoc(v.state.selection.main.from, v.state.selection.main.to) : "";
      st.setOverlay("search", "text", sel && sel.length < 80 && !sel.includes("\n") ? sel : "", inTree && p?.selDir ? p.selDir : "");
      break;
    }
    case "GotoSymbol": st.setOverlay("search", "symbols"); break;
    case "ReformatCode": st.reformat(); break;
    case "Back": st.navBack(-1); break;
    case "Forward": st.navBack(1); break;
    case "ActivateTerminalToolWindow":
      if (!p) break;
      if (!p.terms.length) st.openTerm(); else useStore.setState({ showTerm: !st.showTerm });
      break;
    case "ShowSettings": st.setOverlay("settings"); break;
    case "Tern.ToggleTheme": st.setSettings({ theme: st.settings.theme === "dark" ? "light" : "dark" }); break;
    case "Tern.OpenFolder": api.pickFolder().then((r) => { if (r) st.addProject(r); }); break;
    default: return false;
  }
  return true;
}
