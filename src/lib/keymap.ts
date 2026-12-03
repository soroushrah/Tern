// JetBrains "IntelliJ IDEA Classic" (macOS) keymap, keyed by JetBrains action IDs where they exist.
export interface Action { id: string; title: string; keys: string[] }

export const DEFAULT_ACTIONS: Action[] = [
  { id: "SearchEverywhere", title: "Search Everywhere", keys: ["shift shift"] },
  { id: "GotoFile", title: "Go to File", keys: ["meta+shift+o"] },
  { id: "GotoClass", title: "Go to Class", keys: ["meta+o"] },
  { id: "GotoSymbol", title: "Go to Symbol", keys: ["meta+alt+o"] },
  { id: "RecentFiles", title: "Recent Files", keys: ["meta+e"] },
  { id: "GotoAction", title: "Find Action", keys: ["meta+shift+a"] },
  { id: "FindInPath", title: "Find in Files", keys: ["ctrl+shift+f"] },
  { id: "Find", title: "Find in File", keys: ["meta+f"] },
  { id: "Replace", title: "Replace in File", keys: ["meta+r"] },
  { id: "GotoLine", title: "Go to Line", keys: ["meta+l"] },
  { id: "CommentByLineComment", title: "Comment Line", keys: ["meta+/"] },
  { id: "EditorDuplicate", title: "Duplicate Line", keys: ["meta+d"] },
  { id: "EditorDeleteLine", title: "Delete Line", keys: ["meta+backspace"] },
  { id: "EditorSelectWord", title: "Extend Selection", keys: ["alt+up"] },
  { id: "EditorUnSelectWord", title: "Shrink Selection", keys: ["alt+down"] },
  { id: "SelectNextOccurrence", title: "Select Next Occurrence", keys: ["ctrl+g"] },
  { id: "MoveLineUp", title: "Move Line Up", keys: ["alt+shift+up"] },
  { id: "MoveLineDown", title: "Move Line Down", keys: ["alt+shift+down"] },
  { id: "MoveStatementUp", title: "Move Statement Up", keys: ["meta+shift+up"] },
  { id: "MoveStatementDown", title: "Move Statement Down", keys: ["meta+shift+down"] },
  { id: "EditorJoinLines", title: "Join Lines", keys: ["ctrl+shift+j"] },
  { id: "CollapseRegion", title: "Fold", keys: ["meta+-"] },
  { id: "ExpandRegion", title: "Unfold", keys: ["meta+="] },
  { id: "SaveAll", title: "Save", keys: ["meta+s"] },
  { id: "CloseContent", title: "Close Tab", keys: ["meta+w"] },
  { id: "PreviousTab", title: "Previous Tab", keys: ["meta+shift+["] },
  { id: "NextTab", title: "Next Tab", keys: ["meta+shift+]"] },
  { id: "Back", title: "Back", keys: ["meta+alt+left"] },
  { id: "Forward", title: "Forward", keys: ["meta+alt+right"] },
  { id: "GotoDeclaration", title: "Go to Declaration", keys: ["meta+b"] },
  { id: "GotoImplementation", title: "Go to Implementation", keys: ["meta+alt+b"] },
  { id: "FindUsages", title: "Find Usages", keys: ["alt+f7"] },
  { id: "RenameElement", title: "Rename", keys: ["shift+f6"] },
  { id: "ParameterInfo", title: "Parameter Info", keys: ["meta+p"] },
  { id: "CodeCompletion", title: "Basic Completion", keys: ["ctrl+space"] },
  { id: "ReformatCode", title: "Reformat Code", keys: ["meta+alt+l"] },
  { id: "GotoNextError", title: "Next Error", keys: ["f2"] },
  { id: "GotoPreviousError", title: "Previous Error", keys: ["shift+f2"] },
  { id: "ActivateProjectToolWindow", title: "Toggle Project Panel", keys: ["meta+1"] },
  { id: "ActivateTerminalToolWindow", title: "Toggle Terminal", keys: ["alt+f12"] },
  { id: "Tern.SendToClaude", title: "Send Selection to Claude", keys: ["meta+alt+k"] },
  { id: "Tern.AgentMode", title: "Agent Mode: hide the file tree, give Claude the room", keys: ["meta+alt+a"] },
  { id: "Tern.NewWorktreeSession", title: "New Claude Session in a Git Worktree", keys: ["meta+alt+w"] },
  { id: "Tern.Run", title: "Run Tasks (scripts, Capacitor, builds)…", keys: ["ctrl+r"] },
  { id: "Tern.ToggleClaude", title: "Toggle Claude Panel", keys: ["meta+`", "meta+2"] },
  { id: "Tern.NewSession", title: "New Claude Session", keys: ["meta+alt+n"] },
  { id: "Tern.SwitchProject", title: "Switch Project", keys: ["meta+alt+p"] },
  { id: "Tern.ReviewChanges", title: "Review Changes", keys: ["meta+alt+d"] },
  { id: "Tern.OpenFolder", title: "Open Folder…", keys: ["meta+shift+o"] },
  { id: "ShowSettings", title: "Settings", keys: ["meta+,"] },
  { id: "Tern.ToggleTheme", title: "Toggle Light/Dark Theme", keys: [] },
];

// The user's PhpStorm customizations (~/Library/Application Support/JetBrains/PhpStorm2026.1/keymaps).
export const USER_KEYMAP_XML = `<keymap version="1" name="IntelliJ IDEA Classic copy" parent="Mac OS X">
  <action id="InsertLiveTemplate" />
  <action id="SelectNextOccurrence">
    <keyboard-shortcut first-keystroke="ctrl g" />
    <keyboard-shortcut first-keystroke="meta j" />
  </action>
</keymap>`;

const MOD_ORDER = ["ctrl", "meta", "alt", "shift"];
const MOD_ALIASES: Record<string, string> = { control: "ctrl", ctrl: "ctrl", meta: "meta", cmd: "meta", command: "meta", alt: "alt", option: "alt", shift: "shift" };
export function canon(combo: string): string {
  if (combo === "shift shift") return combo;
  const parts = combo.split("+");
  const key = parts.pop()!;
  // a trailing "+" key would split oddly; none of our keys use it
  return [...MOD_ORDER.filter((m) => parts.includes(m)), key].join("+");
}

const KEY_NAMES: Record<string, string> = {
  ENTER: "enter", BACK_SPACE: "backspace", DELETE: "delete", ESCAPE: "escape", SPACE: "space", TAB: "tab",
  UP: "up", DOWN: "down", LEFT: "left", RIGHT: "right", SLASH: "/", OPEN_BRACKET: "[", CLOSE_BRACKET: "]",
  MINUS: "-", EQUALS: "=", COMMA: ",", PERIOD: ".", BACK_QUOTE: "`", SEMICOLON: ";", QUOTE: "'",
};

/** "meta shift O" / "control LEFT" (JetBrains XML) -> "meta+shift+o" / "ctrl+left" */
export function fromJetBrains(ks: string): string {
  const parts = ks.trim().split(/\s+/);
  if (parts.length === 2 && parts[0].toLowerCase() === "shift" && parts[1].toLowerCase() === "shift") return "shift shift";
  const mods = parts.map((p) => MOD_ALIASES[p.toLowerCase()]).filter(Boolean) as string[];
  const key = parts.filter((p) => !MOD_ALIASES[p.toLowerCase()])[0] ?? "";
  const k = KEY_NAMES[key.toUpperCase()] ?? key.toLowerCase();
  return [...MOD_ORDER.filter((x) => mods.includes(x)), k].join("+");
}

/** Returns actionId -> shortcut list (empty list = unbound). */
export function parseJetBrainsKeymap(xml: string): Record<string, string[]> {
  const doc = new DOMParser().parseFromString(xml, "text/xml");
  const out: Record<string, string[]> = {};
  doc.querySelectorAll("action").forEach((a) => {
    const id = a.getAttribute("id");
    if (!id) return;
    // two-stroke chords are not supported yet, so they are skipped
    out[id] = [...a.querySelectorAll("keyboard-shortcut")].filter((s) => !s.getAttribute("second-keystroke")).map((s) => fromJetBrains(s.getAttribute("first-keystroke") ?? ""));
  });
  return out;
}

/** Extra shortcuts offered when free (none right now: every shortcut comes from the user's own keymap). */
const ALIASES: Record<string, string[]> = {};

export function buildKeymap(overrides: Record<string, string[]> = {}): Action[] {
  // Actions the real keymap mentions keep exactly its shortcuts (even none); the rest use our fallback keys,
  // but only when no other action already owns that shortcut.
  // Only actions Tern implements can block a shortcut; JetBrains actions Tern doesn't have do nothing here, so they must not.
  const registered = new Set(DEFAULT_ACTIONS.map((a) => a.id));
  const used = new Set(Object.entries(overrides).filter(([id]) => registered.has(id)).flatMap(([, v]) => v).map(canon));
  return DEFAULT_ACTIONS.map((a) => {
    if (a.id in overrides) return { ...a, keys: overrides[a.id].map(canon) };
    const keys = a.keys.map(canon).filter((x) => !used.has(x));
    keys.forEach((x) => used.add(x));
    return { ...a, keys };
  }).map((a) => {
    const extra = (ALIASES[a.id] ?? []).filter((x) => !used.has(x));
    extra.forEach((x) => used.add(x));
    return extra.length ? { ...a, keys: [...a.keys, ...extra] } : a;
  });
}

const CODE_KEYS: Record<string, string> = {
  Slash: "/", BracketLeft: "[", BracketRight: "]", Minus: "-", Equal: "=", Comma: ",", Period: ".", Backquote: "`",
  ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", Backspace: "backspace", Enter: "enter",
  Escape: "escape", Space: "space", Tab: "tab", Delete: "delete", Semicolon: ";", Quote: "'",
};

export function normalize(e: Pick<KeyboardEvent, "code" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">): string | null {
  let key: string | undefined = CODE_KEYS[e.code];
  if (!key && /^Key[A-Z]$/.test(e.code)) key = e.code.slice(3).toLowerCase();
  if (!key && /^Digit\d$/.test(e.code)) key = e.code.slice(5);
  if (!key && /^F\d+$/.test(e.code)) key = e.code.toLowerCase();
  if (!key) return null;
  const mods = [e.ctrlKey && "ctrl", e.metaKey && "meta", e.altKey && "alt", e.shiftKey && "shift"].filter(Boolean);
  return [...mods, key].join("+");
}

export function lookup(map: Action[], combo: string): Action | undefined {
  return map.find((a) => a.keys.includes(combo));
}

/** Pretty macOS label: "meta+shift+o" -> "⌘⇧O" */
export function label(combo: string): string {
  if (combo === "shift shift") return "⇧⇧";
  const sym: Record<string, string> = { ctrl: "⌃", alt: "⌥", shift: "⇧", meta: "⌘", backspace: "⌫", enter: "⏎", up: "↑", down: "↓", left: "←", right: "→", escape: "⎋" };
  return combo.split("+").map((p) => sym[p] ?? p.toUpperCase()).join("");
}

/** Detects a quick double-tap of Shift with nothing in between. */
export function createDoubleShift(onDouble: () => void, windowMs = 350) {
  let last = 0; let dirty = false;
  return {
    down(e: Pick<KeyboardEvent, "key" | "repeat">) {
      if (e.repeat) return;
      if (e.key === "Shift") dirty = false; // a new Shift hold starts clean
      else { dirty = true; last = 0; }
    },
    up(e: Pick<KeyboardEvent, "key">, now = Date.now()) {
      if (e.key !== "Shift") return;
      if (dirty) { dirty = false; last = 0; return; }
      if (last && now - last < windowMs) { last = 0; onDouble(); } else last = now;
    },
  };
}

const ctrlToMeta = (combo: string): string => (combo === "shift shift" ? combo : canon(combo.split("+").map((p) => (p === "ctrl" ? "meta" : p)).join("+")));

/**
 * Merge a parent-first chain of JetBrains keymap XMLs. A child's <action> replaces the parent's shortcuts for that id,
 * and a shortcut a child assigns is taken away from other actions inherited from the parent (child wins).
 */
export function resolveChain(xmls: string[], known: Set<string> = new Set(DEFAULT_ACTIONS.map((a) => a.id))): Record<string, string[]> {
  const eff: Record<string, string[]> = {};
  for (const x of xmls) {
    let own = parseJetBrainsKeymap(x);
    // On macOS, PhpStorm shows the root "$default" keymap's Ctrl shortcuts as ⌘ (⌘N = Go to Class, ⌘⇧N = Go to File; Find in Files stays the literal ⌃⇧F).
    // Keymaps that inherit from it (Mac OS X, the user's copy) are literal: their "control" really is the Control key.
    if (/<keymap[^>]*\sname="\$default"/.test(x)) own = Object.fromEntries(Object.entries(own).map(([id, ks]) => [id, ks.map(ctrlToMeta)]));
    // Only actions Tern implements can take a shortcut from each other; unknown actions (Generate, NewElement…) are ignored.
    const claimed = new Set(Object.entries(own).filter(([id]) => known.has(id)).flatMap(([, v]) => v).map(canon));
    for (const id of Object.keys(eff)) if (!(id in own) && known.has(id)) eff[id] = eff[id].filter((c) => !claimed.has(canon(c)));
    for (const [id, keys] of Object.entries(own)) eff[id] = keys.map(canon);
  }
  return eff;
}
