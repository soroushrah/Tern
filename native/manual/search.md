# Search and navigation

One popup, Search Everywhere, finds files, classes, symbols, Tern actions, text in files and recently opened files; shortcuts open it directly on a tab. Switch Project jumps between open projects. Default keys are given; the user can change them in Settings → Shortcuts, and tern_help topic "shortcuts" has the current ones.

## Search Everywhere

- Open it: press ⇧ twice quickly (two Shift presses within 350 ms; "Search Everywhere"), click the title-bar pill "Search everywhere ⇧⇧", or Claude with tern_open `{"view": "search"}` / tern_action SearchEverywhere.
- Box placeholder: "Type to search files, classes, symbols, actions…". Tabs: All, Classes, Files, Symbols, Actions, Text, Recent.
- Keys: Tab / ⇧Tab next / previous tab, ↑↓ move, Enter opens, hovering selects, Esc or a click outside closes. Footer: "↑↓ navigate · ⏎ open · ⇥ next tab", "indexing…" while the index builds, the number of matches, and the checkbox "Include vendor & ignored files".
- Matching is fuzzy: the typed letters in order, preferring word starts and runs of letters.
- All: with an empty box, up to 8 recent files ("Recent") and 6 actions; with text, up to 8 classes, 15 files, 6 symbols and 6 actions.
- Classes: classes, interfaces, traits, enums, structs, types and modules (badges C, I, T, E, S, T, M), up to 50, each "kind · path:line"; Enter opens the file at that line.
- Symbols: the other symbols (functions ƒ, methods, constants…), up to 50, same layout.
- Files: up to 50 files. Recent: the project's open tabs, newest first.
- Actions: every Tern shortcut action with its first key, up to 30; Enter runs it.
- Text: see "Find in Files" below.
- No match: "No results".

## The index

- Up to 200,000 files of the project plus a symbol index of them. `.gitignore` is respected unless "Include vendor & ignored files" is ticked (ticking re-indexes). Never indexed: `.git`, `node_modules`, `target`, `dist`, `build`, `.next`, `.idea`, `.DS_Store`.
- The tree still shows ignored files; only search skips them.
- In a project on another Mac the index and text search run on that Mac.

## Go to File, Go to Class, Go to Symbol, Recent Files, Find Action

Each opens Search Everywhere on one tab:
- "Go to File" (⌘⇧O): Files tab.
- "Go to Class" (⌘O): Classes tab.
- "Go to Symbol" (⌘⌥O): Symbols tab.
- "Recent Files" (⌘E): Recent tab.
- "Find Action" (⌘⇧A): Actions tab; type an action's name (for example "Toggle Light/Dark Theme", which has no key by default) and Enter runs it.

## Find in Files (text search)

- "Find in Files" (⌃⇧F) opens the Text tab. If a single line under 80 characters is selected in the editor, it is filled in. If the file tree has focus, the search is limited to the selected folder.
- Right-click a folder → "Find in This Folder…" limits it to that folder. A scope chip with the folder name and × shows the limit; × searches the whole project again.
- Searches after a 200 ms pause, needs at least 2 characters ("Type at least 2 characters"), ignores case, plain text (no regular expressions), shows the first 300 matches ("first 300 matches" or "N matches"). Rows show the line's text and path:line; Enter opens the file at that line.
- Same file rules as the index (ignored files only with the checkbox), except that a search limited to a folder always includes ignored files in it. Files over 1 MB are skipped.
- "Find Usages" and "Go to Implementation" results (topic editor) also appear in the Text tab as a fixed list that typing does not change.
- Searching inside one file: "Find in File" (⌘F) and "Replace in File" (⌘R) in the editor (topic editor). There is no project-wide replace; ask Claude for that.

## Switch Project

- "Switch Project" (⌘⌥P): popup "Switch project" listing open projects with color dot, name, folder, state ("Claude working" pulsing when a session of it is working, else "Active" for the current project, else "Sleeping" with a moon) and a number key 1–9. Press a number to switch directly, or ↑↓ and Enter; hovering selects. The last row "Open folder…" opens a folder picker to add a project.
- Clicking a project tab in the title bar also switches.
- "Open Folder…" has no default key (run it from Find Action, or give it a key in Settings → Shortcuts); it opens the macOS folder picker directly and adds the folder as a project (or switches to it if open).

## Back, Forward, Go to Line, declarations

Moving inside code (Back / Forward, Go to Line, Go to Declaration, Go to Implementation, Find Usages, Next / Previous Error) is in topic editor.

## What Claude can do

- Open Search Everywhere or any tab for the user with tern_action (SearchEverywhere, GotoFile, GotoClass, GotoSymbol, RecentFiles, GotoAction, FindInPath) or tern_open `{"view": "search"}`; open a project switcher with tern_action Tern.SwitchProject. These only show the popup; Claude cannot type into it.
- For its own searching Claude uses its normal tools (Grep, Glob); to show a result to the user it opens the file at the line with tern_open.
