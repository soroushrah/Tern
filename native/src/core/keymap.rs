//! Tern's shortcuts: one base table (Tern's own keys, "Tern classic"), a preset of the editor you come from on top of
//! it (VS Code, JetBrains, Sublime Text, Zed: small override tables), and the changes you
//! make in Settings → Shortcuts on top of that (saved with your settings).
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct Action { pub id: &'static str, pub title: &'static str, pub keys: Vec<String> }

/// The base table: Tern's own keys ("Tern classic", what Tern had before presets; an existing user keeps exactly these).
pub const DEFAULTS: &[(&str, &str, &[&str])] = &[
    ("SearchEverywhere", "Search Everywhere", &["meta shift shift"]), ("GotoFile", "Go to File", &["meta+shift+o"]), ("GotoClass", "Go to Class", &["meta+o"]), ("GotoSymbol", "Go to Symbol", &["meta+alt+o"]),
    ("RecentFiles", "Recent Files", &["meta+e"]), ("GotoAction", "Find Action", &["meta+shift+a"]), ("FindInPath", "Find in Files", &["meta+shift+f"]), ("ReplaceInPath", "Replace in Files", &["meta+shift+r"]), ("Find", "Find in File", &["meta+f"]),
    ("Replace", "Replace in File", &["meta+r"]), ("GotoLine", "Go to Line", &["meta+l"]), ("CommentByLineComment", "Comment Line", &["meta+/"]), ("EditorDuplicate", "Duplicate Line (in the file tree: the files)", &["meta+d"]),
    ("EditorDeleteLine", "Delete Line (in the file tree: files to the Trash)", &["meta+backspace"]), ("EditorSelectWord", "Extend Selection", &["alt+up"]), ("EditorUnSelectWord", "Shrink Selection", &["alt+down"]),
    ("SelectNextOccurrence", "Select Next Occurrence", &["ctrl+g"]),
    // (the editor's own keys before presets: an action of their own, so a preset can move them)
    ("AddCursorAbove", "Add Cursor Above", &["meta+alt+up"]), ("AddCursorBelow", "Add Cursor Below", &["meta+alt+down"]),
    ("MoveLineUp", "Move Line Up", &["alt+shift+up"]), ("MoveLineDown", "Move Line Down", &["alt+shift+down"]),
    ("MoveStatementUp", "Move Statement Up", &["meta+shift+up"]), ("MoveStatementDown", "Move Statement Down", &["meta+shift+down"]), ("EditorJoinLines", "Join Lines", &["ctrl+shift+j"]),
    ("CollapseRegion", "Fold", &["meta+-"]), ("ExpandRegion", "Unfold", &["meta+="]), ("SaveAll", "Save", &["meta+s"]), ("CloseContent", "Close Tab", &["meta+w"]),
    ("PreviousTab", "Previous Tab", &["meta+shift+["]), ("NextTab", "Next Tab", &["meta+shift+]"]), ("Back", "Back", &["meta+alt+left"]), ("Forward", "Forward", &["meta+alt+right"]),
    ("GotoDeclaration", "Go to Declaration", &["meta+b"]), ("GotoImplementation", "Go to Implementation", &["meta+alt+b"]), ("FindUsages", "Find Usages", &["alt+f7"]), ("RenameElement", "Rename (symbol, or a file in the tree)", &["shift+f6"]),
    ("ParameterInfo", "Parameter Info", &["meta+p"]), ("QuickJavaDoc", "Quick Documentation", &["ctrl+j"]), ("CodeCompletion", "Basic Completion", &["ctrl+space"]), ("ReformatCode", "Reformat Code", &["meta+alt+l"]), ("GotoNextError", "Next Error", &["f2"]),
    ("GotoPreviousError", "Previous Error", &["shift+f2"]), ("ActivateProjectToolWindow", "Toggle Project Panel", &["meta+1"]), ("ActivateTerminalToolWindow", "Toggle Terminal", &["alt+f12"]),
    ("Tern.SendToClaude", "Send Selection to Claude", &["meta+alt+k"]), ("Tern.AgentMode", "Agent Mode: hide the file tree, give Claude the room", &["meta+alt+a"]),
    ("Tern.NewWorktreeSession", "New Claude Session in a Git Worktree", &["meta+alt+w"]), ("Tern.Run", "Run Tasks (scripts, Capacitor, builds)…", &["ctrl+r"]),
    ("Tern.ToggleClaude", "Toggle Claude Panel", &["meta+`", "meta+2"]), ("Tern.Agents", "Show Agents", &["meta+3"]), ("Tern.Inbox", "Agents: Now", &["meta+alt+i"]), ("Synchronize", "Reload All from Disk", &["meta+alt+y"]), ("Tern.NewSession", "New Claude Session", &["meta+alt+n"]), ("Tern.NewFile", "New File…", &["meta+n"]), ("Tern.Minimize", "Minimize", &[]), ("Tern.ZoomIn", "Zoom In", &[]), ("Tern.ZoomOut", "Zoom Out", &[]), ("Tern.ZoomReset", "Actual Size", &[]), ("Tern.SwitchProject", "Switch Project", &["meta+alt+p"]), ("Tern.ProjectSettings", "Project Settings… (where it runs, its Claude account, network, databases)", &["meta+;"]), ("Tern.ProjectNetwork", "Project Network… (this project's network)", &[]), ("Tern.ProjectAccount", "Project Claude Account… (this project's Claude account)", &[]), ("SelectOpenedFileInProjectView", "Select Opened File (in the file tree)", &[]), ("Tern.NextProject", "Next Project", &["ctrl+meta+right"]), ("Tern.PreviousProject", "Previous Project", &["ctrl+meta+left"]),
    // (0.12.0) tabs and panels in windows of their own (ui/wins.rs; the Window menu): macOS' names
    ("Tern.MoveTabToNewWindow", "Move Tab to New Window", &["meta+alt+shift+n"]), ("Tern.MoveToMainWindow", "Move to Main Window", &[]), ("Tern.MergeAllWindows", "Merge All Windows", &[]), ("Tern.ResetLayout", "Reset Layout", &[]),
    ("Tern.ReviewChanges", "Review Changes", &["meta+alt+d"]), ("Tern.OpenFile", "Open File…", &["ctrl+meta+o"]), ("Tern.OpenFolder", "Open Folder…", &[]), ("ShowSettings", "Settings", &["meta+,"]), ("Tern.Keymap", "Keyboard Shortcuts", &[]), ("Tern.ToggleTheme", "Toggle Light/Dark Theme", &[]),
    // the Edit menu's commands, also in Find Action (a tap: no menu bar or keys needed); their keys are the menu's
    ("CloseAllEditorsButActive", "Close Other Tabs", &[]),
    // (0.18.1) the project's terminals (a terminal tab's menu has the same)
    ("Tern.CloseAllTerminals", "Close All Terminals", &[]), ("Tern.CloseOtherTerminals", "Close Other Terminals", &[]),
    // (0.8.4) languages: the file's structure, quick fixes, the type's declaration, the project's problems
    ("FileStructurePopup", "File Structure", &["meta+f12", "ctrl+alt+f"]), ("ShowIntentionActions", "Show Context Actions (Quick Fix)", &["alt+enter"]),
    ("GotoTypeDeclaration", "Go to Type Declaration", &["ctrl+shift+b"]), ("ActivateProblemsViewToolWindow", "Problems", &["meta+6"]),
    // (0.9.1) who calls a function and what it calls (IntelliJ's ⌃⌥H; VS Code's ⇧⌥H in its preset)
    ("CallHierarchy", "Call Hierarchy", &["ctrl+alt+h"]),
    // (0.18.2) what a type is made of and what is made of it (IntelliJ's ⌃H, in its preset)
    ("TypeHierarchy", "Type Hierarchy", &["ctrl+alt+shift+h"]),
    // (0.18.2) commands on code (ui/codeacts.rs): each has a key in every set. Tern classic takes the ones JetBrains' editors use
    // where nothing of Tern had them; none of its old keys, nor what a plain key does in the text (⇧⏎), changes
    ("Generate", "Generate… (in the file tree: a new file)", &["ctrl+enter"]), ("ImplementMethods", "Implement Methods…", &["ctrl+i"]), ("OverrideMethods", "Override Methods…", &["ctrl+shift+o"]),
    ("ExtractMethod", "Extract Method…", &["meta+alt+m"]), ("IntroduceVariable", "Extract Variable…", &["meta+alt+v"]), ("Inline", "Inline…", &["ctrl+meta+i"]), ("Move", "Move…", &["f6", "ctrl+meta+m"]),
    ("SafeDelete", "Safe Delete", &["ctrl+meta+backspace"]), ("CopyReference", "Copy Reference", &["meta+alt+shift+c"]), ("GotoSuperMethod", "Go to Super", &["meta+u"]),
    ("ShowUsages", "Show Usages", &["meta+alt+f7", "ctrl+alt+shift+u"]), ("EditorCompleteStatement", "Complete Statement", &["meta+shift+enter"]), ("EditorStartNewLine", "Start New Line", &["meta+enter"]), ("EditorStartNewLineBefore", "Start New Line Above", &["meta+alt+enter"]),
    ("MethodUp", "Previous Method", &["ctrl+shift+up"]), ("MethodDown", "Next Method", &["ctrl+shift+down"]), ("ActivateStructureToolWindow", "Structure Panel", &["meta+7"]),
    // (0.8.5) packages and runtimes (Project menu, Find Action)
    ("Tern.InstallDependencies", "Install Dependencies", &[]), ("Tern.AddPackage", "Add Package…", &[]), ("Tern.RemovePackage", "Remove Package…", &[]),
    ("Tern.OutdatedPackages", "Check for Outdated Packages", &[]), ("Tern.Runtimes", "Runtimes…", &[]),
    // (0.9.1) files of another machine to this Mac (the selected rows, else the open file): as a browser, or asked where
    ("Tern.DownloadToMac", "Download Here", &[]), ("Tern.DownloadTo", "Download to…", &[]),
    // (0.9.1) the everyday editor actions (ui/editx.rs); Tern classic gets IntelliJ's key where
    // IntelliJ has one and Tern had none (new actions only: no old key changes)
    ("ReopenClosedTab", "Reopen Closed Tab", &[]), ("Switcher", "Switcher (recently used tabs)", &["ctrl+tab", "ctrl+shift+tab"]), ("RecentLocations", "Recent Locations", &["meta+shift+e"]),
    ("SplitVertically", "Split Right", &[]), ("SplitHorizontally", "Split Down", &[]), ("MoveEditorToOppositeTabGroup", "Move Tab to Other Group", &[]), ("Unsplit", "Close Group", &[]),
    ("CommentByBlockComment", "Comment with Block Comment", &["meta+alt+/"]), ("SelectAllOccurrences", "Select All Occurrences", &["ctrl+meta+g"]),
    ("EditorAddCaretPerSelectedLine", "Add Cursors to Line Ends", &["alt+shift+g"]), ("OptimizeImports", "Organize Imports", &["ctrl+alt+o"]),
    ("QuickImplementations", "Peek Definition", &["alt+space", "meta+y"]), ("EditorToggleCase", "Toggle Case", &["meta+shift+u"]),
    ("Tern.Uppercase", "Transform to Uppercase", &[]), ("Tern.Lowercase", "Transform to Lowercase", &[]), ("Tern.TitleCase", "Transform to Title Case", &[]), ("Tern.SortLines", "Sort Lines", &[]), ("Tern.Transpose", "Transpose", &[]),
    ("HideAllWindows", "Hide All Panels (zen)", &["meta+shift+f12", "ctrl+alt+z"]), ("GotoTest", "Go to Test", &["meta+shift+t"]),
    ("ToggleBookmark", "Toggle Bookmark", &["f3", "ctrl+alt+m"]), ("ShowBookmarks", "Show Bookmarks", &["meta+f3", "ctrl+alt+shift+m"]),
    // (0.9.1) git in the editor, Local History and snippets (ui/gitgutter.rs): JetBrains' ⌃⌥⇧↓ / ↑ between changes (VS
    // Code's ⌥F5 / ⇧⌥F5 in its preset), IntelliJ's ⌘J live templates and ⌘⌥T Surround With
    ("VcsShowNextChangeMarker", "Next Change", &["ctrl+alt+shift+down"]), ("VcsShowPrevChangeMarker", "Previous Change", &["ctrl+alt+shift+up"]),
    ("Annotate", "Annotate with Git Blame", &[]), ("LocalHistory.ShowHistory", "Show Local History", &[]),
    ("InsertLiveTemplate", "Insert Live Template…", &["meta+j"]), ("SurroundWith", "Surround With…", &["meta+alt+t"]),
    // (0.9.1) debugging (ui/debugui.rs, the Run menu): IntelliJ's keys here (Tern classic gets them where they were
    // free), VS Code's and Zed's in their presets; the second keys without F-keys are the same in every preset:
    // ⌃⌥D start / continue, ⌃⌥⇧D stop, ⌃⌥R restart, ⌃⌥S step over, ⌃⌥T step into, ⌃⌥⇧T step out, ⌃⌥⇧P pause,
    // ⌃⌥K toggle breakpoint, ⌃⌥V evaluate. IntelliJ's ⌃D (Debug) only in the JetBrains preset: elsewhere ⌃D is macOS's
    // "delete forward" in text (TEXT_CTRL_KEYS)
    ("Debug", "Start Debugging / Continue", &["ctrl+alt+d"]), ("Resume", "Continue (Resume Program)", &["meta+alt+r"]), ("Pause", "Pause Program", &["ctrl+alt+shift+p"]),
    ("StepOver", "Step Over", &["f8", "ctrl+alt+s"]), ("StepInto", "Step Into", &["f7", "ctrl+alt+t"]), ("StepOut", "Step Out", &["shift+f8", "ctrl+alt+shift+t"]),
    ("Stop", "Stop Debugging", &["meta+f2", "ctrl+alt+shift+d"]), ("Rerun", "Restart Debugging", &["ctrl+alt+r"]),
    ("ToggleLineBreakpoint", "Toggle Breakpoint", &["meta+f8", "ctrl+alt+k"]), ("EvaluateExpression", "Evaluate Expression", &["alt+f8", "ctrl+alt+v"]),
    ("ActivateDebugToolWindow", "Debug Panel", &["meta+5"]), ("Tern.DebugAddConfig", "Add Configuration…", &[]),
    ("EditUndo", "Undo", &[]), ("EditRedo", "Redo", &[]), ("EditCut", "Cut", &[]), ("EditCopy", "Copy", &[]), ("EditPaste", "Paste", &[]), ("EditSelectAll", "Select All", &[]),
];
/// (0.9.1) VS Code's and Zed's debug keys (F5 start / continue, ⇧F5 stop, ⇧⌘F5 restart, F6 pause, F10 / F11 / ⇧F11
/// steps, F9 breakpoint, ⇧⌘D the debug view), each with its second key without an F-key.
const VSCODE_DEBUG: &[(&str, &[&str])] = &[
    ("Debug", &["f5", "ctrl+alt+d"]), ("Resume", &[]), ("Stop", &["shift+f5", "ctrl+alt+shift+d"]), ("Rerun", &["meta+shift+f5", "ctrl+alt+r"]), ("Pause", &["f6", "ctrl+alt+shift+p"]),
    ("StepOver", &["f10", "ctrl+alt+s"]), ("StepInto", &["f11", "ctrl+alt+t"]), ("StepOut", &["shift+f11", "ctrl+alt+shift+t"]), ("ToggleLineBreakpoint", &["f9", "ctrl+alt+k"]),
    ("EvaluateExpression", &["ctrl+alt+v"]), ("ActivateDebugToolWindow", &["meta+shift+d"]),
];

/// The presets: (id, name shown, what it changes on the base). Every key an action gets from its preset replaces that
/// action's base keys; an action not in the table keeps its base keys where they are free. A key a preset gives to one
/// action is taken from the action that had it in the base.
/// Written from the editors' own default keymaps for macOS: VS Code's `keybindings` (MIT), IntelliJ's
/// "Mac OS X 10.5+" keymap (Apache-2.0), Sublime Text's "Default (OSX).sublime-keymap"; Zed's default macOS keymap (GPL)
/// was only read, not copied. Every F-key action has a second key without an F-key (Macs use F-keys for brightness and
/// sound), and keys macOS keeps for itself are never used (see RESERVED; ⌘` cycles a Mac app's windows).
/// The second keys for F-key actions are the same in every preset: ⌃⌥B definition, ⌃⌥I implementation, ⌃⌥U usages,
/// ⌃⌥N rename (⌃⌥⇧R in JetBrains Classic, where ⌃⌥N is New File…), ⌃⌥E / ⌃⌥⇧E next / previous problem, ⌃` terminal.
pub const PRESETS: &[(&str, &str, &[(&str, &[&str])])] = &[
    ("vscode", "VS Code", VSCODE), ("jetbrains", "JetBrains", JETBRAINS), ("jetbrains-classic", "JetBrains Classic", JETBRAINS_CLASSIC), ("sublime", "Sublime Text", SUBLIME), ("zed", "Zed", ZED), ("classic", "Tern classic", CLASSIC),
];
/// Tern classic: every key Tern had before presets, plus documented additions only (an existing user's keys keep
/// working): Find in Files is ⌘⇧F like everywhere else and still ⌃⇧F, its key before 0.9.0.
const CLASSIC: &[(&str, &[&str])] = &[("FindInPath", &["meta+shift+f", "ctrl+shift+f"])];
/// For a new install (most people come from VS Code); an existing user keeps "classic" until they pick another.
pub const NEW_INSTALL_PRESET: &str = "vscode";

const VSCODE: &[(&str, &[&str])] = &[
    ("Tern.ZoomIn", &["meta+="]), ("Tern.ZoomOut", &["meta+-"]), ("Tern.ZoomReset", &["meta+0"]),
    ("GotoFile", &["meta+p"]), ("GotoAction", &["meta+shift+p"]), ("GotoClass", &[]), ("GotoSymbol", &["meta+t"]), ("FileStructurePopup", &["meta+shift+o", "ctrl+alt+f"]), ("ShowIntentionActions", &["meta+."]), ("ActivateProblemsViewToolWindow", &["meta+shift+m"]), ("Tern.OpenFolder", &["meta+o"]),
    ("RecentFiles", &[]), ("ReplaceInPath", &["meta+shift+h"]), ("Replace", &["meta+alt+f"]), ("GotoLine", &["ctrl+g"]),
    ("EditorDuplicate", &["alt+shift+down"]), ("EditorDeleteLine", &["meta+shift+k"]), ("EditorSelectWord", &["ctrl+meta+shift+right"]), ("EditorUnSelectWord", &["ctrl+meta+shift+left"]),
    ("SelectNextOccurrence", &["meta+d"]), ("MoveLineUp", &["alt+up"]), ("MoveLineDown", &["alt+down"]), ("MoveStatementUp", &[]), ("MoveStatementDown", &[]),
    ("EditorJoinLines", &["ctrl+j"]), ("CollapseRegion", &["meta+alt+["]), ("ExpandRegion", &["meta+alt+]"]),
    ("PreviousTab", &["meta+shift+[", "meta+alt+left"]), ("NextTab", &["meta+shift+]", "meta+alt+right"]), ("Back", &["ctrl+-"]), ("Forward", &["ctrl+shift+-"]),
    ("GotoDeclaration", &["f12", "ctrl+alt+b"]), ("GotoImplementation", &["meta+f12", "ctrl+alt+i"]), ("FindUsages", &["shift+f12", "ctrl+alt+u"]), ("RenameElement", &["f2", "ctrl+alt+n"]),
    ("ParameterInfo", &["meta+shift+space"]), ("QuickJavaDoc", &["meta+k meta+i"]), ("CodeCompletion", &["ctrl+space", "meta+i"]), ("ReformatCode", &["alt+shift+f"]),
    ("GotoNextError", &["f8", "ctrl+alt+e"]), ("GotoPreviousError", &["shift+f8", "ctrl+alt+shift+e"]), ("ActivateProjectToolWindow", &["meta+b", "meta+1"]), ("ActivateTerminalToolWindow", &["ctrl+`"]),
    ("Tern.ToggleClaude", &["meta+escape", "meta+2"]), ("Tern.Keymap", &["meta+k meta+s"]), ("CloseAllEditorsButActive", &["meta+alt+t"]),
    ("CallHierarchy", &["alt+shift+h"]),
    // (0.9.1) VS Code's ⌥F5 / ⇧⌥F5 between changes; no key for Insert Snippet (⌘J is VS Code's panel)
    ("VcsShowNextChangeMarker", &["alt+f5", "ctrl+alt+shift+down"]), ("VcsShowPrevChangeMarker", &["alt+shift+f5", "ctrl+alt+shift+up"]), ("InsertLiveTemplate", &[]),
    // (0.9.1) ⌃Tab is the tab switcher (recently used); ⌘⇧T reopens a closed tab; ⌘⇧E is VS Code's Explorer
    ("Switcher", &["ctrl+tab", "ctrl+shift+tab"]), ("ReopenClosedTab", &["meta+shift+t"]), ("GotoTest", &[]), ("RecentLocations", &[]),
    ("SplitVertically", &["meta+\\"]), ("SplitHorizontally", &["meta+k meta+\\"]), ("MoveEditorToOppositeTabGroup", &["ctrl+meta+right"]),
    // (0.9.3) VS Code's ⌃⌘→ moves the editor to the other group: the projects go on ⌃⌘[ / ⌃⌘] here
    ("Tern.NextProject", &["ctrl+meta+]"]), ("Tern.PreviousProject", &["ctrl+meta+["]), ("Unsplit", &["meta+k w"]),
    ("CommentByBlockComment", &["alt+shift+a"]), ("SelectAllOccurrences", &["meta+shift+l"]), ("EditorAddCaretPerSelectedLine", &["alt+shift+i"]), ("OptimizeImports", &["alt+shift+o"]),
    ("QuickImplementations", &["alt+f12", "ctrl+alt+p"]), ("EditorToggleCase", &[]), ("Tern.Transpose", &["ctrl+t"]), ("HideAllWindows", &["meta+k z"]), ("ToggleBookmark", &[]), ("ShowBookmarks", &[]),
    // (0.18.2) ⌘⏎ / ⌘⇧⏎ start a line below / above, as there; ⌘U is the cursor's undo there
    ("EditorStartNewLineBefore", &["meta+shift+enter"]), ("EditorCompleteStatement", &["ctrl+shift+enter"]), ("GotoSuperMethod", &["ctrl+meta+u"]),
];
const JETBRAINS: &[(&str, &[&str])] = &[
    // (File Structure is ⌘F12: its own action since 0.8.4)
    ("GotoSymbol", &["meta+alt+o"]),
    // ⌘[ / ⌘] as in IntelliJ (the web view keeps them for its own pages)
    ("Back", &["meta+[", "meta+alt+left"]), ("Forward", &["meta+]", "meta+alt+right"]),
    ("QuickJavaDoc", &["ctrl+j", "f1"]), ("CodeCompletion", &["ctrl+space", "alt+escape"]),
    ("FindUsages", &["alt+f7", "ctrl+alt+u"]), ("RenameElement", &["shift+f6", "ctrl+alt+n"]), ("GotoNextError", &["f2", "ctrl+alt+e"]), ("GotoPreviousError", &["shift+f2", "ctrl+alt+shift+e"]),
    ("ActivateTerminalToolWindow", &["alt+f12", "ctrl+`"]), ("Tern.ToggleClaude", &["meta+escape", "meta+2"]),
    // (0.9.1) IntelliJ's macOS keymap: Debug is ⌃D (Run ⌃R)
    ("Debug", &["ctrl+d", "ctrl+alt+d"]),
    // (0.18.2) the new commands on code have only keys that were free here: ⌘N stays New File…, ⌃H and ⇧⏎ what they do in the text
    // (add a cursor: also double-tap ⌥ and hold it, then ↑ / ↓)
];
/// (0.18.2) JetBrains' other Mac keymap, "IntelliJ IDEA Classic" (its file is "Mac OS X"; the same in all of its editors, so one
/// set for every language). A key macOS keeps for itself is left out (⌃← / ⌃→ tabs, ⌃↑ / ⌃↓ methods) and the other JetBrains
/// set's is there. Where one of its keys was Tern's own, the editor's wins and Tern's action has another.
const JETBRAINS_CLASSIC: &[(&str, &[&str])] = &[
    ("GotoFile", &["meta+shift+n"]), ("GotoClass", &["meta+n"]), ("GotoSymbol", &["meta+alt+shift+n"]), ("FindInPath", &["ctrl+shift+f"]), ("ReplaceInPath", &["ctrl+shift+r"]), ("Find", &["meta+f", "alt+f3"]), ("GotoLine", &["meta+g"]),
    ("EditorDeleteLine", &["meta+y"]), ("EditorSelectWord", &["meta+w"]), ("EditorUnSelectWord", &["meta+shift+w"]), ("CloseContent", &["meta+f4", "ctrl+alt+w"]), ("CommentByBlockComment", &["ctrl+shift+/", "meta+shift+/"]),
    ("OptimizeImports", &["meta+alt+o"]), ("QuickImplementations", &["meta+shift+i", "alt+space"]), ("ToggleBookmark", &["f11", "ctrl+alt+m"]), ("ShowBookmarks", &["shift+f11", "meta+2", "ctrl+alt+shift+m"]),
    ("QuickJavaDoc", &["ctrl+j"]), ("CodeCompletion", &["ctrl+space", "alt+escape"]), ("FindUsages", &["alt+f7", "ctrl+alt+u"]), ("RenameElement", &["shift+f6", "ctrl+alt+shift+r"]), ("GotoNextError", &["f2", "ctrl+alt+e"]), ("GotoPreviousError", &["shift+f2", "ctrl+alt+shift+e"]),
    ("Debug", &["shift+f9", "ctrl+alt+d"]), ("Resume", &["f9", "meta+alt+r"]), ("Rerun", &["ctrl+f5", "ctrl+alt+r"]), ("Tern.Run", &["shift+f10", "ctrl+r"]), ("AddCursorAbove", &["ctrl+alt+up"]), ("AddCursorBelow", &["ctrl+alt+down"]),
    ("Generate", &["ctrl+n", "ctrl+enter"]), ("ImplementMethods", &["meta+i"]), ("OverrideMethods", &["meta+o"]), ("Inline", &["meta+alt+n"]), ("TypeHierarchy", &["ctrl+h"]), ("EditorStartNewLine", &["shift+enter"]), ("SafeDelete", &["meta+delete", "ctrl+meta+backspace"]),
    ("ActivateTerminalToolWindow", &["alt+f12", "ctrl+alt+`"]), ("Tern.ToggleTheme", &["ctrl+`"]), ("Tern.ToggleClaude", &["meta+escape"]), ("Tern.Agents", &["ctrl+meta+a"]), ("Tern.Inbox", &["ctrl+meta+i"]),
    ("Tern.NewSession", &["ctrl+meta+n"]), ("Tern.NewFile", &["ctrl+alt+n"]), ("Tern.SwitchProject", &["ctrl+meta+p"]), ("Tern.MoveTabToNewWindow", &["ctrl+alt+shift+n"]),
];
const SUBLIME: &[(&str, &[&str])] = &[
    ("GotoFile", &["meta+p", "meta+t"]), ("GotoAction", &["meta+shift+p"]), ("GotoClass", &[]), ("GotoSymbol", &["meta+shift+r"]), ("FileStructurePopup", &["meta+r", "ctrl+alt+f"]), ("Tern.OpenFolder", &["meta+o"]),
    ("RecentFiles", &[]), ("Replace", &["meta+alt+f"]), ("ReplaceInPath", &["meta+alt+shift+f"]), ("GotoLine", &["ctrl+g"]),
    ("EditorDuplicate", &["meta+shift+d"]), ("EditorDeleteLine", &["ctrl+shift+k"]), ("EditorSelectWord", &["meta+shift+space"]), ("EditorUnSelectWord", &[]),
    ("SelectNextOccurrence", &["meta+d"]), ("AddCursorAbove", &["ctrl+shift+up"]), ("AddCursorBelow", &["ctrl+shift+down"]),
    ("MoveLineUp", &["ctrl+meta+up"]), ("MoveLineDown", &["ctrl+meta+down"]), ("MoveStatementUp", &[]), ("MoveStatementDown", &[]),
    ("EditorJoinLines", &["meta+j"]), ("CollapseRegion", &["meta+alt+["]), ("ExpandRegion", &["meta+alt+]"]),
    ("PreviousTab", &["meta+shift+[", "meta+alt+left"]), ("NextTab", &["meta+shift+]", "meta+alt+right"]), ("Back", &["ctrl+-"]), ("Forward", &["ctrl+shift+-"]),
    ("GotoDeclaration", &["f12", "meta+alt+down"]), ("FindUsages", &["shift+f12", "ctrl+alt+u"]), ("RenameElement", &["shift+f6", "ctrl+alt+n"]),
    ("ParameterInfo", &["ctrl+shift+space"]), ("CodeCompletion", &["ctrl+space", "alt+escape"]),
    ("GotoNextError", &["f2", "ctrl+alt+e"]), ("GotoPreviousError", &["shift+f2", "ctrl+alt+shift+e"]),
    ("ActivateProjectToolWindow", &["meta+k meta+b", "meta+1"]), ("ActivateTerminalToolWindow", &["alt+f12", "ctrl+`"]), ("Tern.Run", &["meta+b"]),
    ("Tern.ToggleClaude", &["meta+escape", "meta+2"]),
    // (0.9.1) ⌃Tab: recently used tabs; layouts ⌥⌘2 (two columns), ⌥⇧⌘2 (two rows), ⌥⌘1 (one); ⌘⇧L splits the selection into lines
    ("Switcher", &["ctrl+tab", "ctrl+shift+tab"]), ("ReopenClosedTab", &["meta+shift+t"]), ("GotoTest", &[]), ("RecentLocations", &[]),
    ("SplitVertically", &["meta+alt+2"]), ("SplitHorizontally", &["meta+alt+shift+2"]), ("Unsplit", &["meta+alt+1"]), ("EditorAddCaretPerSelectedLine", &["meta+shift+l"]),
    ("OptimizeImports", &[]), ("QuickImplementations", &[]), ("EditorToggleCase", &[]), ("Tern.Transpose", &["ctrl+t"]), ("HideAllWindows", &[]), ("ToggleBookmark", &[]), ("ShowBookmarks", &[]),
    // (0.18.2) ⌘⏎ / ⌘⇧⏎ start a line below / above, as there; ⌘U is the cursor's undo there
    ("EditorStartNewLineBefore", &["meta+shift+enter"]), ("EditorCompleteStatement", &["ctrl+shift+enter"]), ("GotoSuperMethod", &["ctrl+meta+u"]), ("MethodUp", &["ctrl+alt+up"]), ("MethodDown", &["ctrl+alt+down"]),
];
const ZED: &[(&str, &[&str])] = &[
    ("Tern.ZoomIn", &["meta+="]), ("Tern.ZoomOut", &["meta+-"]), ("Tern.ZoomReset", &["meta+0"]),
    ("GotoFile", &["meta+p"]), ("GotoAction", &["meta+shift+p"]), ("GotoClass", &[]), ("GotoSymbol", &["meta+t"]), ("FileStructurePopup", &["meta+shift+o", "ctrl+alt+f"]), ("ShowIntentionActions", &["meta+."]), ("ActivateProblemsViewToolWindow", &["meta+shift+m"]), ("Tern.OpenFolder", &["meta+o"]),
    ("RecentFiles", &[]), ("ReplaceInPath", &["meta+shift+h"]), ("Replace", &["meta+alt+f"]), ("GotoLine", &["ctrl+g"]),
    ("EditorDuplicate", &["alt+shift+down"]), ("EditorDeleteLine", &["meta+shift+k"]), ("EditorSelectWord", &["ctrl+shift+right"]), ("EditorUnSelectWord", &["ctrl+shift+left"]),
    ("SelectNextOccurrence", &["meta+d"]), ("MoveLineUp", &["alt+up"]), ("MoveLineDown", &["alt+down"]), ("MoveStatementUp", &[]), ("MoveStatementDown", &[]),
    ("EditorJoinLines", &["ctrl+j"]), ("CollapseRegion", &["meta+alt+["]), ("ExpandRegion", &["meta+alt+]"]),
    ("PreviousTab", &["meta+shift+[", "meta+alt+left"]), ("NextTab", &["meta+shift+]", "meta+alt+right"]), ("Back", &["ctrl+-"]), ("Forward", &["ctrl+shift+-"]),
    ("GotoDeclaration", &["f12", "ctrl+alt+b"]), ("GotoImplementation", &["shift+f12", "ctrl+alt+i"]), ("FindUsages", &["alt+shift+f12", "ctrl+alt+u"]), ("RenameElement", &["f2", "ctrl+alt+n"]),
    ("ParameterInfo", &["meta+i"]), ("QuickJavaDoc", &["meta+k meta+i"]), ("CodeCompletion", &["ctrl+space", "alt+escape"]), ("ReformatCode", &["meta+shift+i"]),
    ("GotoNextError", &["f8", "ctrl+alt+e"]), ("GotoPreviousError", &["shift+f8", "ctrl+alt+shift+e"]), ("ActivateProjectToolWindow", &["meta+b", "meta+1"]), ("ActivateTerminalToolWindow", &["ctrl+`"]),
    ("Tern.ToggleClaude", &["meta+escape", "meta+2"]), ("Tern.Keymap", &["meta+k meta+s"]), ("CloseAllEditorsButActive", &["meta+alt+t"]),
    // (0.9.1) ⌃Tab: the tab switcher; ⌘\ / ⌘K ↓ split; ⇧Esc zooms the editor (all panels hidden)
    ("Switcher", &["ctrl+tab", "ctrl+shift+tab"]), ("ReopenClosedTab", &["meta+shift+t"]), ("GotoTest", &[]), ("RecentLocations", &[]),
    ("SplitVertically", &["meta+\\"]), ("SplitHorizontally", &["meta+k down"]),
    ("CommentByBlockComment", &["alt+shift+a"]), ("SelectAllOccurrences", &["meta+shift+l"]), ("EditorAddCaretPerSelectedLine", &[]), ("OptimizeImports", &["alt+shift+o"]),
    ("QuickImplementations", &[]), ("EditorToggleCase", &[]), ("Tern.Transpose", &["ctrl+t"]), ("HideAllWindows", &["shift+escape"]), ("ToggleBookmark", &[]), ("ShowBookmarks", &[]),
    // (0.18.2) ⌘⏎ / ⌘⇧⏎ start a line below / above, as there; ⌘U is the cursor's undo there
    ("EditorStartNewLineBefore", &["meta+shift+enter"]), ("EditorCompleteStatement", &["ctrl+shift+enter"]), ("GotoSuperMethod", &["ctrl+meta+u"]),
];

/// (0.9.1) The ⌃-letter keys of macOS's (and Emacs') text editing (⌃A line start, ⌃B / ⌃F back / forward, ⌃D delete
/// forward, ⌃E line end, ⌃H delete back, ⌃K kill, ⌃N / ⌃P line down / up, ⌃O open line, ⌃T transpose, ⌃V page down,
/// ⌃Y yank): a new action never takes one in a preset whose editor does not bind it there itself.
pub const TEXT_CTRL_KEYS: &[&str] = &["ctrl+a", "ctrl+b", "ctrl+d", "ctrl+e", "ctrl+f", "ctrl+h", "ctrl+k", "ctrl+n", "ctrl+o", "ctrl+p", "ctrl+t", "ctrl+v", "ctrl+y"];
/// Keys macOS keeps for itself: never in a preset, and refused when you record one. (⌘` too, except in Tern classic,
/// which keeps it for Toggle Claude as before.)
pub const RESERVED: &[(&str, &str)] = &[
    ("meta+space", "Spotlight"), ("ctrl+meta+space", "the emoji viewer"), ("meta+tab", "switching apps"), ("meta+`", "switching this app's windows"), ("meta+h", "Hide Tern"), ("meta+alt+h", "Hide Others"),
    ("meta+m", "Minimize"), ("meta+q", "Quit"), ("ctrl+meta+q", "Lock Screen"), ("meta+alt+escape", "Force Quit"), ("meta+shift+3", "screenshots"), ("meta+shift+4", "screenshots"), ("meta+shift+5", "screenshots"),
    ("ctrl+left", "switching Spaces"), ("ctrl+right", "switching Spaces"), ("ctrl+up", "Mission Control"), ("ctrl+down", "App Exposé"), ("ctrl+meta+d", "Look Up"), ("meta+f5", "VoiceOver"), ("meta+alt+f5", "Accessibility"),
];
/// What macOS does with a key it keeps for itself (None: the key is free).
pub fn reserved(combo: &str) -> Option<&'static str> { let c = canon(combo); RESERVED.iter().find(|r| r.0 == c).map(|r| r.1) }

pub fn preset_table(id: &str) -> &'static [(&'static str, &'static [&'static str])] { PRESETS.iter().find(|p| p.0 == id).map(|p| p.2).unwrap_or(&[]) }
/// A preset's table with its debug keys (VS Code's and Zed's have their own: VSCODE_DEBUG).
fn preset_entries(id: &str) -> impl Iterator<Item = &'static (&'static str, &'static [&'static str])> { preset_table(id).iter().chain(if matches!(id, "vscode" | "zed") { VSCODE_DEBUG.iter() } else { [].iter() }) }
pub fn preset_name(id: &str) -> &'static str { PRESETS.iter().find(|p| p.0 == id).map(|p| p.1).unwrap_or("Tern classic") }
/// A preset id as saved (an unknown or missing one is Tern classic).
pub fn preset_id(id: Option<&str>) -> &'static str { id.and_then(|i| PRESETS.iter().find(|p| p.0 == i)).map(|p| p.0).unwrap_or("classic") }

const MOD_ORDER: [&str; 4] = ["ctrl", "meta", "alt", "shift"];
fn modname(p: &str) -> Option<&'static str> { Some(match p.to_lowercase().as_str() { "control" | "ctrl" => "ctrl", "meta" | "cmd" | "command" => "meta", "alt" | "option" => "alt", "shift" => "shift", _ => return None }) }
fn canon_one(combo: &str) -> String {
    // "meta++" would split oddly: a trailing '+' is the key itself
    let (mods, key) = match combo.strip_suffix("++") { Some(m) => (m, "+"), None => match combo.rfind('+') { Some(i) if i + 1 < combo.len() => (&combo[..i], &combo[i + 1..]), _ => ("", combo) } };
    let parts: Vec<&str> = mods.split('+').filter(|p| !p.is_empty()).collect();
    let mut out: Vec<&str> = MOD_ORDER.iter().copied().filter(|m| parts.iter().any(|p| modname(p) == Some(m))).collect(); let k = key.to_lowercase(); out.push(&k); out.join("+")
}
/// One shortcut in Tern's form: modifiers in a fixed order ("ctrl+meta+alt+shift+key"); a chord is its steps with a
/// space between ("meta+k meta+s"); "shift shift" is a double Shift, "meta shift shift" a double Shift with ⌘ held
/// (0.10.2: Search Everywhere's default; a double Shift alone fired while typing).
pub fn is_double_shift(combo: &str) -> bool { combo == "shift shift" || combo == "meta shift shift" }
pub fn canon(combo: &str) -> String {
    if is_double_shift(combo) { return combo.into() }
    combo.split_whitespace().map(canon_one).collect::<Vec<_>>().join(" ")
}
pub fn is_chord(combo: &str) -> bool { !is_double_shift(combo) && combo.contains(' ') }
/// An F-key shortcut (F1–F19): Macs use those keys for brightness and sound unless fn is held.
pub fn is_fkey(combo: &str) -> bool { combo.split_whitespace().any(|s| { let k = s.rsplit('+').next().unwrap_or(""); k.len() >= 2 && k.starts_with('f') && k[1..].chars().all(|c| c.is_ascii_digit()) }) }

/// The keymap of a preset with your changes: your keys win; then the preset's; then Tern's base keys where they are free.
pub fn build_for(preset: &str, overrides: &HashMap<String, Vec<String>>) -> Vec<Action> {
    let registered: HashSet<&str> = DEFAULTS.iter().map(|a| a.0).collect();
    let mut used: HashSet<String> = overrides.iter().filter(|(id, _)| registered.contains(id.as_str())).flat_map(|(_, v)| v.iter().map(|c| canon(c))).collect();
    let mut from_preset: HashMap<&str, Vec<String>> = HashMap::new();
    for (id, keys) in preset_entries(preset) {
        if overrides.contains_key(*id) { continue }
        let ks: Vec<String> = keys.iter().map(|c| canon(c)).filter(|c| !used.contains(c)).collect();
        for k in &ks { used.insert(k.clone()); }
        from_preset.insert(id, ks);
    }
    DEFAULTS.iter().map(|(id, title, keys)| {
        if let Some(o) = overrides.get(*id) { return Action { id, title, keys: o.iter().map(|c| canon(c)).collect() } }
        if let Some(p) = from_preset.remove(id) { return Action { id, title, keys: p } }
        let ks: Vec<String> = keys.iter().map(|c| canon(c)).filter(|c| !used.contains(c)).collect();
        for k in &ks { used.insert(k.clone()); }
        Action { id, title, keys: ks }
    }).collect()
}
/// buildKeymap of Tern classic: the user's keymap wins; Tern's fallbacks only where the shortcut is free.
#[cfg(test)] pub fn build(overrides: &HashMap<String, Vec<String>>) -> Vec<Action> { build_for("classic", overrides) }
/// An action's keys in a preset, without your changes (what Reset brings back).
pub fn preset_keys(preset: &str, id: &str) -> Vec<String> { build_for(preset, &HashMap::new()).into_iter().find(|a| a.id == id).map(|a| a.keys).unwrap_or_default() }
/// "VS Code keys" / "JetBrains keys · 3 changed"
pub fn source(preset: &str, changed: usize) -> String { let p = preset_name(preset); if changed == 0 { format!("{p} keys") } else { format!("{p} keys · {changed} changed") } }
/// Tern's shortcuts with your changes (Settings → Shortcuts), read from the saved settings.
pub fn load() -> (Vec<Action>, String) {
    let v = std::fs::read_to_string(super::store::state_path()).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()).unwrap_or_default();
    let o: HashMap<String, Vec<String>> = serde_json::from_value(v["settings"]["shortcuts"].clone()).unwrap_or_default();
    let p = preset_id(v["settings"]["keymapPreset"].as_str());
    (build_for(p, &o), source(p, o.len()))
}
/// A key press while recording a shortcut → "meta+shift+o"; None for a lone modifier. A shortcut needs ⌘, ⌃ or ⌥
/// (or is an F-key), so plain typing never triggers one; keys macOS keeps for itself are refused.
pub fn from_keystroke(ctrl: bool, meta: bool, alt: bool, shift: bool, key: &str) -> Option<Result<String, String>> {
    let k = key.to_lowercase();
    if ["shift", "control", "alt", "platform", "function", "capslock", ""].contains(&k.as_str()) { return None }
    let fkey = k.len() >= 2 && k.starts_with('f') && k[1..].chars().all(|c| c.is_ascii_digit());
    if !(ctrl || meta || alt || fkey) { return Some(Err("Use ⌘, ⌃ or ⌥ with a key (or an F-key)".into())) }
    let mut parts = vec![]; if ctrl { parts.push("ctrl") } if meta { parts.push("meta") } if alt { parts.push("alt") } if shift { parts.push("shift") }
    parts.push(&k);
    let c = canon(&parts.join("+"));
    if let Some(what) = reserved(&c) { return Some(Err(format!("{} belongs to macOS ({what}): choose another", label(&c)))) }
    Some(Ok(c))
}
/// "meta+shift+o" → GPUI keystroke "cmd-shift-o" (a chord: "cmd-k cmd-s")
pub fn to_gpui(combo: &str) -> Option<String> {
    if is_double_shift(combo) || combo.trim().is_empty() { return None }
    Some(combo.split_whitespace().map(|s| s.split('+').map(|p| match p { "meta" => "cmd", "ctrl" => "ctrl", "alt" => "alt", "shift" => "shift", k => k }).collect::<Vec<_>>().join("-")).collect::<Vec<_>>().join(" "))
}
/// "meta+shift+o" → "⌘⇧O"; a chord "⌘K ⌘S"
pub fn label(combo: &str) -> String {
    if combo == "shift shift" { return "⇧⇧".into() }
    if combo == "meta shift shift" { return "⌘⇧⇧".into() }
    combo.split_whitespace().map(|s| s.split('+').map(|p| match p { "ctrl" => "⌃".into(), "alt" => "⌥".into(), "shift" => "⇧".into(), "meta" => "⌘".into(), "backspace" => "⌫".into(), "enter" => "⏎".into(), "up" => "↑".into(), "down" => "↓".into(), "left" => "←".into(), "right" => "→".into(), "escape" => "⎋".into(), "space" => "Space".into(), "tab" => "⇥".into(), "delete" => "⌦".into(), k => k.to_uppercase() }).collect::<String>()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn your_changes_win_and_free_keys_stay_with_the_defaults() {
        let mut o = HashMap::new();
        o.insert("Find".to_string(), vec!["meta+shift+o".to_string()]);
        let map = build(&o);
        assert_eq!(map.iter().find(|a| a.id == "Find").unwrap().keys, vec!["meta+shift+o"]);
        assert!(map.iter().find(|a| a.id == "GotoFile").unwrap().keys.is_empty(), "the key moved: the default holder gives it up");
        assert_eq!(map.iter().find(|a| a.id == "GotoClass").unwrap().keys, vec!["meta+o"], "others keep theirs");
        o.insert("Replace".to_string(), vec![]);
        assert!(build(&o).iter().find(|a| a.id == "Replace").unwrap().keys.is_empty(), "cleared");
        assert_eq!(to_gpui("meta+shift+o").as_deref(), Some("cmd-shift-o"));
    }
    #[test]
    fn a_key_press_becomes_a_shortcut() {
        assert_eq!(from_keystroke(false, true, false, true, "P"), Some(Ok("meta+shift+p".into())));
        assert_eq!(from_keystroke(true, false, true, false, "k"), Some(Ok("ctrl+alt+k".into())));
        assert_eq!(from_keystroke(false, false, false, false, "f5"), Some(Ok("f5".into())));
        assert!(matches!(from_keystroke(false, false, false, true, "a"), Some(Err(_))), "plain typing is not a shortcut");
        assert_eq!(from_keystroke(false, true, false, false, "shift"), None, "a lone modifier: keep listening");
    }
    fn key_of(map: &[Action], id: &str) -> Vec<String> { map.iter().find(|a| a.id == id).unwrap().keys.clone() }
    fn holder(map: &[Action], key: &str) -> Option<&'static str> { map.iter().find(|a| a.keys.iter().any(|k| k == key)).map(|a| a.id) }
    /// The table of Tern 0.8.x, before presets (frozen from `git show origin/main:native/src/core/keymap.rs`): what an
    /// existing user's keys were.
    const BEFORE_PRESETS: &[(&str, &[&str])] = &[
        ("SearchEverywhere", &["shift shift"]), ("GotoFile", &["meta+shift+o"]), ("GotoClass", &["meta+o"]), ("GotoSymbol", &["meta+alt+o"]),
        ("RecentFiles", &["meta+e"]), ("GotoAction", &["meta+shift+a"]), ("FindInPath", &["ctrl+shift+f"]), ("Find", &["meta+f"]),
        ("Replace", &["meta+r"]), ("GotoLine", &["meta+l"]), ("CommentByLineComment", &["meta+/"]), ("EditorDuplicate", &["meta+d"]),
        ("EditorDeleteLine", &["meta+backspace"]), ("EditorSelectWord", &["alt+up"]), ("EditorUnSelectWord", &["alt+down"]),
        ("SelectNextOccurrence", &["ctrl+g"]), ("MoveLineUp", &["alt+shift+up"]), ("MoveLineDown", &["alt+shift+down"]),
        ("MoveStatementUp", &["meta+shift+up"]), ("MoveStatementDown", &["meta+shift+down"]), ("EditorJoinLines", &["ctrl+shift+j"]),
        ("CollapseRegion", &["meta+-"]), ("ExpandRegion", &["meta+="]), ("SaveAll", &["meta+s"]), ("CloseContent", &["meta+w"]),
        ("PreviousTab", &["meta+shift+["]), ("NextTab", &["meta+shift+]"]), ("Back", &["meta+alt+left"]), ("Forward", &["meta+alt+right"]),
        ("GotoDeclaration", &["meta+b"]), ("GotoImplementation", &["meta+alt+b"]), ("FindUsages", &["alt+f7"]), ("RenameElement", &["shift+f6"]),
        ("ParameterInfo", &["meta+p"]), ("QuickJavaDoc", &["ctrl+j"]), ("CodeCompletion", &["ctrl+space"]), ("ReformatCode", &["meta+alt+l"]), ("GotoNextError", &["f2"]),
        ("GotoPreviousError", &["shift+f2"]), ("ActivateProjectToolWindow", &["meta+1"]), ("ActivateTerminalToolWindow", &["alt+f12"]),
        ("Tern.SendToClaude", &["meta+alt+k"]), ("Tern.AgentMode", &["meta+alt+a"]),
        ("Tern.NewWorktreeSession", &["meta+alt+w"]), ("Tern.Run", &["ctrl+r"]),
        ("Tern.ToggleClaude", &["meta+`", "meta+2"]), ("Tern.Agents", &["meta+3"]), ("Tern.Inbox", &["meta+alt+i"]), ("Synchronize", &["meta+alt+y"]), ("Tern.NewSession", &["meta+alt+n"]), ("Tern.SwitchProject", &["meta+alt+p"]),
        ("Tern.ReviewChanges", &["meta+alt+d"]), ("Tern.OpenFolder", &[]), ("ShowSettings", &["meta+,"]), ("Tern.ToggleTheme", &[]),
        ("CloseAllEditorsButActive", &[]),
        ("EditUndo", &[]), ("EditRedo", &[]), ("EditCut", &[]), ("EditCopy", &[]), ("EditPaste", &[]), ("EditSelectAll", &[]),
    ];
    /// The keys Tern classic adds to an action of BEFORE_PRESETS (each documented in REGRESSIONS.md and the manual).
    const CLASSIC_ADDITIONS: &[(&str, &str)] = &[("FindInPath", "meta+shift+f")];
    /// Old keys the owner replaced on purpose: (action, old key, new key). (0.10.2) A double Shift alone fired while
    /// typing; Search Everywhere's default is ⌘ held + Shift twice in every preset.
    const CLASSIC_REPLACED: &[(&str, &str, &str)] = &[("SearchEverywhere", "shift shift", "meta shift shift")];
    /// Tern classic is the keys Tern had before presets (an existing user's keys never change by themselves): every old
    /// key still does what it did, and only the documented additions come on top (new actions get keys nobody had).
    #[test]
    fn tern_classic_is_todays_keys() {
        let m = build_for("classic", &HashMap::new());
        let old_keys: HashSet<String> = BEFORE_PRESETS.iter().flat_map(|(_, ks)| ks.iter().map(|k| canon(k))).collect();
        for (id, keys) in BEFORE_PRESETS {
            let now = key_of(&m, id);
            for k in keys.iter() { let k = CLASSIC_REPLACED.iter().find(|r| r.0 == *id && r.1 == *k).map(|r| r.2).unwrap_or(k); assert!(now.contains(&canon(k)), "{id}: {k} still works in Tern classic ({now:?})"); }
            for k in &now { assert!(keys.iter().any(|o| canon(o) == *k) || CLASSIC_ADDITIONS.contains(&(id, k.as_str())) || CLASSIC_REPLACED.iter().any(|r| r.0 == *id && r.2 == k.as_str()), "{id}: {k} is not an old key nor a documented addition"); }
        }
        for a in m.iter().filter(|a| !BEFORE_PRESETS.iter().any(|o| o.0 == a.id)) { for k in &a.keys { assert!(!old_keys.contains(k), "the new action {} takes {k}, an old key", a.id); } }
        assert_eq!(holder(&m, "ctrl+shift+f"), Some("FindInPath"), "Find in Files keeps ⌃⇧F"); assert_eq!(holder(&m, "meta+shift+f"), Some("FindInPath"));
        assert_eq!(holder(&m, "meta+shift+o"), Some("GotoFile")); assert_eq!(holder(&m, "meta+p"), Some("ParameterInfo"));
        assert_eq!(holder(&m, "meta+`"), Some("Tern.ToggleClaude"), "classic keeps ⌘` as before");
        assert_eq!(preset_id(None), "classic", "no preset saved: classic"); assert_eq!(preset_id(Some("nonsense")), "classic");
    }
    #[test]
    fn the_vs_code_preset_has_vs_codes_keys() {
        let m = build_for("vscode", &HashMap::new());
        for (k, id) in [("meta+p", "GotoFile"), ("meta+shift+p", "GotoAction"), ("meta+shift+f", "FindInPath"), ("meta+shift+h", "ReplaceInPath"), ("f12", "GotoDeclaration"), ("shift+f12", "FindUsages"), ("f2", "RenameElement"),
            ("meta+d", "SelectNextOccurrence"), ("alt+up", "MoveLineUp"), ("meta+shift+k", "EditorDeleteLine"), ("ctrl+g", "GotoLine"), ("meta+t", "GotoSymbol"), ("meta+k meta+s", "Tern.Keymap"), ("ctrl+-", "Back"), ("meta+b", "ActivateProjectToolWindow"), ("ctrl+`", "ActivateTerminalToolWindow")] {
            assert_eq!(holder(&m, k), Some(id), "{k}");
        }
        assert!(key_of(&m, "MoveStatementUp").is_empty(), "⌘⇧↑ selects to the top in VS Code");
        assert!(key_of(&m, "GotoClass").is_empty(), "⌘O opens a folder");
        assert_eq!(holder(&m, "alt+shift+h"), Some("CallHierarchy"), "VS Code's Show Call Hierarchy");
    }
    #[test]
    fn the_jetbrains_preset_fixes_the_old_differences() {
        let m = build_for("jetbrains", &HashMap::new());
        for (k, id) in [("meta+shift+f", "FindInPath"), ("meta+shift+r", "ReplaceInPath"), ("meta+f12", "FileStructurePopup"), ("alt+enter", "ShowIntentionActions"), ("meta+[", "Back"), ("meta+]", "Forward"), ("meta+b", "GotoDeclaration"), ("meta+d", "EditorDuplicate"), ("meta+shift+o", "GotoFile"), ("alt+f7", "FindUsages"), ("shift+f6", "RenameElement"), ("ctrl+alt+h", "CallHierarchy")] {
            assert_eq!(holder(&m, k), Some(id), "{k}");
        }
    }
    /// Every preset: no key twice, no key macOS keeps (⌘` neither, except classic), and every F-key action also has a
    /// key without an F-key.
    #[test]
    fn every_preset_is_safe_on_a_mac() {
        for (p, name, table) in PRESETS {
            let m = build_for(p, &HashMap::new());
            let mut seen = HashSet::new();
            for a in &m { for k in &a.keys { assert!(seen.insert(k.clone()), "{name}: {k} twice"); if *p != "classic" || k != "meta+`" { assert!(reserved(k).is_none(), "{name}: {k} is macOS's ({})", a.id); } } }
            // (Tern classic is exactly the keys before presets: its F-key actions are reached by Find Action and the menus)
            if *p != "classic" { for a in &m { if a.keys.iter().any(|k| is_fkey(k)) { assert!(a.keys.iter().any(|k| !is_fkey(k)), "{name}: {} has only F-keys", a.id); } } }
            for (id, _) in table.iter() { assert!(DEFAULTS.iter().any(|d| d.0 == *id), "{name}: unknown action {id}"); }
            if ["vscode", "jetbrains", "jetbrains-classic"].contains(p) { assert!(holder(&m, "meta+`").is_none(), "{name}: ⌘` is the system's"); }
        }
    }
    /// (0.9.1) ⌃D started debugging in Tern classic (and Sublime's preset), so it no longer deleted forward in the
    /// editor: a ⌃-letter text key of macOS is never newly taken, except where that preset's editor binds it itself
    /// (IntelliJ's ⌃D Debug; VS Code's, Sublime's and Zed's ⌃T is Transpose, the same as macOS's).
    #[test]
    fn text_ctrl_keys_stay_text_keys() {
        let old: HashSet<String> = BEFORE_PRESETS.iter().flat_map(|(_, ks)| ks.iter().map(|k| canon(k))).collect();
        let own: &[(&str, &str, &str)] = &[("jetbrains", "ctrl+d", "Debug"), ("jetbrains-classic", "ctrl+n", "Generate"), ("jetbrains-classic", "ctrl+h", "TypeHierarchy"), ("vscode", "ctrl+t", "Tern.Transpose"), ("sublime", "ctrl+t", "Tern.Transpose"), ("zed", "ctrl+t", "Tern.Transpose")];
        for (p, name, _) in PRESETS {
            let m = build_for(p, &HashMap::new());
            for k in TEXT_CTRL_KEYS {
                let Some(id) = holder(&m, k) else { continue };
                if *p == "classic" { assert!(old.contains(*k), "Tern classic: {k} is newly taken by {id} (a text key)"); continue }
                assert!(own.contains(&(p, k, id)) || old.contains(*k), "{name}: {k} is taken by {id}, which its editor does not bind there");
            }
        }
        let c = build_for("classic", &HashMap::new());
        assert_eq!(holder(&c, "ctrl+d"), None, "⌃D deletes forward in Tern classic");
        assert_eq!(holder(&c, "ctrl+alt+d"), Some("Debug"));
        assert_eq!(holder(&build_for("jetbrains", &HashMap::new()), "ctrl+d"), Some("Debug"), "IntelliJ's macOS keymap");
        for p in ["vscode", "sublime", "zed"] { assert_ne!(holder(&build_for(p, &HashMap::new()), "ctrl+d"), Some("Debug"), "{p}"); }
    }
    /// (0.9.1) the everyday editor actions: each editor's own keys in its preset (research-ide.md section 1), none
    /// where the editor has none, and Tern classic only gains keys nobody had (IntelliJ's, where it has one).
    #[test]
    fn the_new_editor_actions_have_each_editors_keys() {
        let vs = build_for("vscode", &HashMap::new());
        for (k, id) in [("meta+shift+t", "ReopenClosedTab"), ("ctrl+tab", "Switcher"), ("ctrl+shift+tab", "Switcher"), ("meta+\\", "SplitVertically"), ("alt+shift+a", "CommentByBlockComment"), ("meta+shift+l", "SelectAllOccurrences"),
            ("alt+shift+i", "EditorAddCaretPerSelectedLine"), ("alt+shift+o", "OptimizeImports"), ("alt+f12", "QuickImplementations"), ("ctrl+alt+p", "QuickImplementations"), ("meta+k z", "HideAllWindows"), ("meta+b", "ActivateProjectToolWindow")] {
            assert_eq!(holder(&vs, k), Some(id), "VS Code {k}");
        }
        assert!(key_of(&vs, "GotoTest").is_empty() && key_of(&vs, "ToggleBookmark").is_empty() && key_of(&vs, "RecentLocations").is_empty(), "VS Code has none built in");
        let jb = build_for("jetbrains", &HashMap::new());
        for (k, id) in [("meta+shift+t", "GotoTest"), ("ctrl+tab", "Switcher"), ("meta+shift+e", "RecentLocations"), ("meta+alt+/", "CommentByBlockComment"), ("ctrl+meta+g", "SelectAllOccurrences"), ("alt+shift+g", "EditorAddCaretPerSelectedLine"),
            ("ctrl+alt+o", "OptimizeImports"), ("alt+space", "QuickImplementations"), ("meta+y", "QuickImplementations"), ("meta+shift+u", "EditorToggleCase"), ("meta+shift+f12", "HideAllWindows"), ("f3", "ToggleBookmark"), ("meta+f3", "ShowBookmarks"), ("meta+1", "ActivateProjectToolWindow")] {
            assert_eq!(holder(&jb, k), Some(id), "JetBrains {k}");
        }
        assert!(key_of(&jb, "ReopenClosedTab").is_empty() && key_of(&jb, "SplitVertically").is_empty(), "JetBrains has no default for these");
        let zed = build_for("zed", &HashMap::new()); let st = build_for("sublime", &HashMap::new());
        assert_eq!(holder(&zed, "meta+shift+t"), Some("ReopenClosedTab")); assert_eq!(holder(&zed, "meta+\\"), Some("SplitVertically")); assert_eq!(holder(&zed, "shift+escape"), Some("HideAllWindows"));
        assert_eq!(holder(&st, "meta+shift+t"), Some("ReopenClosedTab")); assert_eq!(holder(&st, "meta+shift+l"), Some("EditorAddCaretPerSelectedLine")); assert_eq!(holder(&st, "ctrl+meta+g"), Some("SelectAllOccurrences")); assert_eq!(holder(&st, "meta+alt+2"), Some("SplitVertically"));
        // Tern classic: the new actions' keys, and nothing else changed (tern_classic_is_todays_keys checks the old ones)
        let c = build_for("classic", &HashMap::new());
        for (id, want) in [("ReopenClosedTab", vec![]), ("Switcher", vec!["ctrl+tab", "ctrl+shift+tab"]), ("RecentLocations", vec!["meta+shift+e"]), ("GotoTest", vec!["meta+shift+t"]), ("ToggleBookmark", vec!["f3", "ctrl+alt+m"]), ("HideAllWindows", vec!["meta+shift+f12", "ctrl+alt+z"])] {
            assert_eq!(key_of(&c, id), want, "classic {id}");
        }
    }
    /// (REGRESSIONS 20) A set that 0.18.1 had keeps every key it had, and what is new takes none of the text's own.
    #[test]
    fn every_key_of_0_18_1_does_what_it_did() {
        const TEXT: &[&str] = &["meta+delete", "alt+delete", "alt+backspace", "ctrl+backspace", "ctrl+delete", "shift+backspace", "shift+delete", "shift+enter", "shift+tab", "alt+left", "alt+right", "alt+shift+left", "alt+shift+right", "meta+left", "meta+right", "meta+up", "meta+down", "ctrl+shift+a", "ctrl+shift+e", "ctrl+home", "ctrl+end"];
        let old: Vec<(&str, &str, Vec<&str>)> = include_str!("keymap_0181.txt").lines().map(|l| { let mut c = l.split('\t'); let set = c.next().unwrap(); (PRESETS.iter().map(|p| p.0).find(|p| p.starts_with(set)).unwrap(), c.next().unwrap(), c.next().unwrap().split(" | ").collect()) }).collect(); let mut sets = HashSet::new();
        for (set, id, keys) in &old { sets.insert(*set); let m = build_for(set, &HashMap::new()); for k in keys { assert_eq!(holder(&m, k), Some(*id), "{set}: {k}"); } }
        assert_eq!(sets.len(), 5);
        for set in sets { let m = build_for(set, &HashMap::new()); for k in TEXT.iter().chain(TEXT_CTRL_KEYS) { if let Some(id) = holder(&m, k) { assert!(old.iter().any(|o| o.0 == set && o.1 == id && o.2.contains(k)), "{set}: {k} is the text's, not {id}'s"); } } }
    }
    /// (0.18.2) The commands on code have a key in every set, and a second one without an F-key or the ⌦ many keyboards lack.
    #[test]
    fn every_command_on_code_has_a_key_in_every_set() {
        for (p, name, _) in PRESETS { let m = build_for(p, &HashMap::new());
            for id in ["Generate", "ImplementMethods", "OverrideMethods", "ExtractMethod", "IntroduceVariable", "Inline", "Move", "SafeDelete", "CopyReference", "GotoSuperMethod", "TypeHierarchy", "ActivateStructureToolWindow", "ShowUsages", "EditorCompleteStatement", "EditorStartNewLine", "EditorStartNewLineBefore", "MethodUp", "MethodDown", "Tern.OpenFile", "Tern.NewFile", "Tern.NewSession"] {
                assert!(key_of(&m, id).iter().any(|k| !is_fkey(k) && !k.ends_with("+delete")), "{name}: {id} has {:?}", key_of(&m, id)); } }
    }
    /// The Classic set of JetBrains' editors: every action the two share has the keys of its file ("Mac OS X" and what that takes
    /// from "$default"), but for the ones macOS keeps.
    #[test]
    fn the_jetbrains_classic_set_has_that_keymaps_keys() {
        let m = build_for("jetbrains-classic", &HashMap::new());
        for (k, id) in [("meta+n", "GotoClass"), ("meta+shift+n", "GotoFile"), ("meta+alt+shift+n", "GotoSymbol"), ("ctrl+shift+f", "FindInPath"), ("ctrl+shift+r", "ReplaceInPath"), ("meta+f", "Find"), ("alt+f3", "Find"), ("meta+r", "Replace"), ("meta+g", "GotoLine"), ("meta+/", "CommentByLineComment"), ("ctrl+shift+/", "CommentByBlockComment"), ("meta+shift+/", "CommentByBlockComment"),
            ("meta+d", "EditorDuplicate"), ("meta+y", "EditorDeleteLine"), ("meta+w", "EditorSelectWord"), ("meta+shift+w", "EditorUnSelectWord"), ("ctrl+g", "SelectNextOccurrence"), ("alt+shift+up", "MoveLineUp"), ("alt+shift+down", "MoveLineDown"), ("meta+shift+up", "MoveStatementUp"), ("ctrl+shift+j", "EditorJoinLines"), ("meta+-", "CollapseRegion"), ("meta+=", "ExpandRegion"), ("meta+s", "SaveAll"), ("meta+f4", "CloseContent"),
            ("meta+alt+left", "Back"), ("meta+alt+right", "Forward"), ("meta+b", "GotoDeclaration"), ("meta+alt+b", "GotoImplementation"), ("ctrl+shift+b", "GotoTypeDeclaration"), ("alt+f7", "FindUsages"), ("meta+alt+f7", "ShowUsages"), ("shift+f6", "RenameElement"), ("f6", "Move"), ("meta+delete", "SafeDelete"), ("meta+p", "ParameterInfo"), ("ctrl+j", "QuickJavaDoc"), ("ctrl+space", "CodeCompletion"), ("meta+alt+l", "ReformatCode"), ("meta+alt+o", "OptimizeImports"),
            ("f2", "GotoNextError"), ("shift+f2", "GotoPreviousError"), ("meta+1", "ActivateProjectToolWindow"), ("meta+2", "ShowBookmarks"), ("meta+5", "ActivateDebugToolWindow"), ("meta+6", "ActivateProblemsViewToolWindow"), ("meta+7", "ActivateStructureToolWindow"), ("alt+f12", "ActivateTerminalToolWindow"), ("ctrl+tab", "Switcher"), ("meta+e", "RecentFiles"), ("meta+shift+a", "GotoAction"), ("meta+f12", "FileStructurePopup"), ("alt+enter", "ShowIntentionActions"),
            ("ctrl+alt+h", "CallHierarchy"), ("ctrl+h", "TypeHierarchy"), ("meta+shift+i", "QuickImplementations"), ("meta+shift+u", "EditorToggleCase"), ("meta+shift+t", "GotoTest"), ("f11", "ToggleBookmark"), ("shift+f11", "ShowBookmarks"), ("meta+j", "InsertLiveTemplate"), ("meta+alt+t", "SurroundWith"), ("ctrl+n", "Generate"), ("ctrl+enter", "Generate"), ("meta+i", "ImplementMethods"), ("meta+o", "OverrideMethods"), ("meta+alt+m", "ExtractMethod"), ("meta+alt+v", "IntroduceVariable"), ("meta+alt+n", "Inline"), ("meta+u", "GotoSuperMethod"),
            ("shift+f9", "Debug"), ("f9", "Resume"), ("f8", "StepOver"), ("f7", "StepInto"), ("shift+f8", "StepOut"), ("meta+f2", "Stop"), ("ctrl+f5", "Rerun"), ("meta+f8", "ToggleLineBreakpoint"), ("alt+f8", "EvaluateExpression"), ("shift+f10", "Tern.Run"), ("meta+shift+enter", "EditorCompleteStatement"), ("shift+enter", "EditorStartNewLine"), ("meta+alt+enter", "EditorStartNewLineBefore"), ("meta+alt+shift+c", "CopyReference"), ("ctrl+`", "Tern.ToggleTheme")] {
            assert_eq!(holder(&m, k), Some(id), "{k}");
        }
    }
    #[test]
    fn your_changes_win_over_the_preset() {
        let mut o = HashMap::new();
        o.insert("GotoLine".to_string(), vec!["meta+p".to_string()]);
        let m = build_for("vscode", &o);
        assert_eq!(key_of(&m, "GotoLine"), vec!["meta+p"]);
        assert!(key_of(&m, "GotoFile").is_empty(), "the preset's holder gives the key up");
        assert_eq!(preset_keys("vscode", "GotoFile"), vec!["meta+p"], "Reset brings the preset's key back");
        assert_eq!(source("vscode", 1), "VS Code keys · 1 changed");
    }
    #[test]
    fn chords_are_shortcuts_too() {
        assert_eq!(canon("cmd+k  cmd+s"), "meta+k meta+s");
        assert_eq!(canon("shift+ctrl+K"), "ctrl+shift+k");
        assert_eq!(to_gpui("meta+k meta+s").as_deref(), Some("cmd-k cmd-s"));
        assert_eq!(label("meta+k meta+s"), "⌘K ⌘S");
        assert!(is_chord("meta+k meta+i") && !is_chord("shift shift") && !is_chord("meta shift shift") && !is_chord("meta+p"));
        assert_eq!((label("meta shift shift"), to_gpui("meta shift shift"), canon("meta shift shift")), ("⌘⇧⇧".to_string(), None, "meta shift shift".to_string()));
        assert!(is_fkey("shift+f12") && !is_fkey("meta+f"));
    }
    #[test]
    fn keys_macos_keeps_are_refused() {
        assert!(matches!(from_keystroke(false, true, false, false, "h"), Some(Err(e)) if e.contains("macOS")));
        assert!(matches!(from_keystroke(true, false, false, false, "left"), Some(Err(_))));
        assert!(matches!(from_keystroke(false, true, false, false, "space"), Some(Err(_))));
        assert_eq!(from_keystroke(false, true, false, false, "escape"), Some(Ok("meta+escape".into())));
    }
}
