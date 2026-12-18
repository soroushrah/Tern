# Search and navigation

One popup, Search Everywhere, finds files, classes, symbols, Tern actions, text in files and recently opened files; shortcuts open it directly on a tab. Switch Project jumps between open projects and recent ones (0.13.0; topic overview). Find in Files and Replace in Files search and change text across the project. Default keys are given; the user can change them in Settings → Shortcuts, and tern_help topic "shortcuts" has the current ones.

## Search Everywhere

- Open it: hold ⌘ and press Shift twice, with no other key in between ("Search Everywhere", ⌘⇧⇧, within 0.4 s; 0.10.2: a double Shift alone, like PhpStorm's, fired while typing, so it is no longer the default; a keymap imported from JetBrains keeps it), click the title-bar pill "Search everywhere ⌘⇧⇧", or Claude with tern_open `{"view": "search"}` / tern_action SearchEverywhere. The same keys again while it is open tick or untick "Include libraries".
- Box placeholder: "Type to search files, classes, symbols, actions…". Tabs: All, Classes, Files, Symbols, Actions, Text, Recent.
- Keys: Tab / ⇧Tab next / previous tab, ↑↓ move, Enter opens, hovering selects, Esc or a click outside closes. Footer: "↑↓ navigate · ⏎ open · ⇥ next tab", what is still working ("Indexing…", "Indexing symbols…", "Searching… N files"), the number of matches, and the checkbox "Include libraries" (a tap on it works too; JetBrains' "Project and Libraries": also the project's dependency folders).
- While the project is still being read the list says "Indexing the project…" (or "Searching…", "Indexing symbols…") with a spinner, never "No results"; when the project's machine cannot answer (another Mac away) the list shows that error in red. "No results" only when nothing matches.
- Enter before the answer to what was typed has come waits for it and opens its first row; it never runs a row of an older list (for example an action) unless the user picked that row with the arrows or a click.
- Matching is fuzzy (the same matcher as the Helix editor, fzf-style; names in any script and with accents work, `u` also finds `Ü`): the typed letters in order, preferring word starts, path separators, camelCase and runs of letters. Spaces separate parts that may match anywhere in the path ("user controller" finds `app/Http/Controllers/UserController.php`). An exact path or path end (`input/state.rs`) comes first, then an exact file name, then a name that starts with the text; open tabs and recently opened files rank higher, files in the current file's folder a little higher; vendored copies (`vendor/`, `node_modules/`…) a little lower.
- (0.9.1) The typed letters are shown bold in the accent colour in each row (a file's in its name and its folder, a class's or symbol's in its name). Where they matched is worked out where the project is, for the rows sent only, and comes with them (also from another machine).
- `file:line` and `file:line:col` (for example `UserController.php:12` or `UserController.php:12:5`) find the file and open it at that line and column.
- All: with an empty box, up to 8 recently opened files ("Recent") and 6 actions; with text, up to 8 classes, 15 files, 6 symbols and 6 actions.
- Classes: classes, interfaces, traits, enums, structs, records, types and modules (badges C, I, T, E, S, T, M), up to 50, each "kind · path:line"; Enter opens the file at that line.
- Symbols: the other symbols (functions and methods ƒ, constants K, properties P, macros #, Spring endpoints ⇄), up to 50, same layout.
- Files: up to 50 files. Recent: recently opened files of the project, newest first (kept with the project, at most 50, also after their tab was closed and after a restart).
- Actions: every Tern shortcut action with its first key; Enter runs it.
- Text: see "Find in Files" below.

## The index

- Limits: the list keeps at most 1,000,000 files (and 96 MB of their names); past that the footer says "first N files (the limit)". A Find in Files search reads at most 300,000 files or 4 GB, then stops and says "Searched the first N files (X GB, the limit): narrow it with a file mask or search a folder".
- Tern keeps a list of the project's files where the project is (this Mac, or the other machine for a remote project). It is read once in the background (about 0.2 s for 66,000 files), then kept up to date by Tern's file watcher (files made, renamed or removed by Finder, git, Claude or a terminal appear at once), so opening Search Everywhere again never reads the project again. Up to 1,000,000 files ("first N files" in the footer past that).
- Symbols (classes, functions, methods, constants…) are read in the background the first time a tab needs them (All with text, Classes, Symbols), from the project's own files first; the file rows never wait for them. Only files whose kind has symbol patterns are read (PHP, JavaScript/TypeScript/Vue/Svelte, Python, Rust, Java, Kotlin, Go, C/C++/Objective-C, C#, Ruby, Swift), each at most 512 KB. Up to 4,000,000 symbols per project; past that the footer says "symbols: the first 4000000 (the limit)".
- The lists are freed when the project is closed, and after 15 minutes in which no one searched the project (read again on the next search; checked every minute, also when no one searches again).
- (0.9.1) Which files, as in JetBrains: every file under the project, also the ones `.gitignore` lists (component packages installed into the project are found), except two kinds of folders. Never listed (anywhere in the project): `.git`, `.hg`, `.svn`, `target`, `dist`, `build`, `out`, `.next`, `.nuxt`, `.svelte-kit`, `.turbo`, `.parcel-cache`, `.cache`, `coverage`, `.idea`, `.vscode-test`, `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.gradle`, `DerivedData`, Laravel's `storage/framework`, `storage/app`, `storage/logs`, `bootstrap/cache` and the `public/storage` link, log files (`*.log`), and `.DS_Store` files (0.9.1: these hold no code and are often huge; the tree still shows them, and a file open in the editor can still be searched with ⌘F). Dependency folders of every language: `node_modules`, `vendor` (Composer, Go, Bundler, a Cargo vendor), `.venv` and `venv` (Python), `Pods` (iOS): only with "Include libraries" ticked (a separate list, read the first time it is ticked, freed with the project), also when `.gitignore` lists them.
- Settings → Editor → "Skip files listed in .gitignore" (off by default; VS Code's way): what `.gitignore` lists is left out of Search Everywhere, Go to File, Find / Replace in Files and the chat's @ list (Include libraries still adds the dependency folders). The project's machine applies these rules; an older Tern there gets its old "Include vendor & ignored files" flag (on unless that setting is on) and behaves as before. The other way round, an older Tern connecting to this machine (it has no such setting) keeps the meaning its checkbox always had: unticked, `.gitignore` is respected (it does not start seeing gitignored files by itself); ticked, everything with the libraries.
- (Before 0.9.1 the checkbox was "Include vendor & ignored files" and `.gitignore` was respected by default: ⇧⇧ twice now ticks "Include libraries".)
- The tree shows every file; only search leaves the folders above out.
- In a project on another machine the list, the symbols, the ranking and the text search all run on that machine; only the top rows (50 per tab) come to this device. An older Tern there sends its whole lists once instead (ranked here); updating Tern there makes it work as here.

## Go to File, Go to Class, Go to Symbol, Recent Files, Find Action

Each opens Search Everywhere on one tab:
- "Go to File" (⌘⇧O): Files tab.
- "Go to Class" (⌘O): Classes tab.
- "Go to Symbol" (⌘⌥O): Symbols tab.
- "Recent Files" (⌘E): Recent tab.
- "Find Action" (⌘⇧A): Actions tab; type an action's name (for example "Toggle Light/Dark Theme", which has no key by default) and Enter runs it.
- Keys above are Tern classic's. VS Code and Zed presets: Go to File ⌘P, Go to Symbol ⌘T, File Structure ⌘⇧O, Recent Files no key (0.9.1: ⌃Tab is the tab switcher, "Switcher (recently used tabs)", in every preset; topic editor), Find Action ⌘⇧P, Go to Line ⌃G, Replace in Files ⌘⇧H. JetBrains: as above (File Structure ⌘F12). Sublime Text: Go to File ⌘P or ⌘T, File Structure ⌘R, Go to Symbol ⌘⇧R, Find Action ⌘⇧P, Go to Line ⌃G, Replace in Files ⌥⌘⇧F. Find in Files is ⌘⇧F in every preset. Every action, with its current key, is in Find Action and in the menu bar (Edit → Find, Go, Code).

## Find in Files (text search)

- "Find in Files" (⌘⇧F, as in PhpStorm and VS Code; also in the editor, where it used to open the file's own Replace) opens the Text tab. If a single line under 80 characters is selected in the editor, it is filled in (selected, so typing replaces it). If the file tree has focus, the search is limited to the selected folder.
- Right-click a folder → "Find in This Folder…" limits it to that folder. A scope chip with the folder name and × shows the limit; × searches the whole project again.
- Options under the box (a tap or a key, kept while Tern runs): "Aa" Match Case (⌥C), "W" Words (whole words, ⌥W), ".*" Regex (⌥X; Rust regular expressions, line by line unless the expression has `\n`, below), a "File mask: *.php, !vendor/**" box (globs separated by commas: `*.php` searches only those, `!vendor/**` leaves those out), and "Replace" (Replace in Files, below).
- Searches 0.15 s after typing stops, needs at least 2 characters ("Type at least 2 characters"). It runs where the project is with ripgrep's own search (all cores, binary files and files over 16 MB skipped); matches stream in while it works ("Searching… N files"), and a newer query stops the older search (an old search never shows its results over a newer one or over another list; a remote machine that gets an older query late refuses it). Switching to another tab of the popup stops a running text search (it runs again when the Text tab is shown). An invalid regular expression or file mask is said in red.
- Results are grouped by file: a heading row per file (badge, name, folder, number of matches; a click opens the file) and one row per match with its line number and the line's text, the match highlighted. Enter or a click opens the file at the match's line and column with the match selected (the first match is selected when results come). The footer says "N matches in M files"; at most 5,000 matches ("first 5000 matches in M files").
- Open files with unsaved edits are searched as shown in their editor, not as saved on disk; only when the search would read their file (the file mask, `.gitignore` and the folders never searched count for them too).
- A match longer than 4 KB (`.*` over a minified line) is listed with the start of its line and is never replaced. A file that starts with a byte order mark counts it as the first character of line 1, as the editor does.
- (0.9.1) Across lines: a Regex with `\n` (or `\r`) searches across lines, as ripgrep -U (`^` and `$` then match at each line; `.` still stops at a line end). A match over several lines is listed at its first line with its start highlighted to the line's end and a "↵ +N lines" mark (tooltip "This match goes on for N more lines"); opening it selects the whole match; Replace replaces all of it (checked against the file as it is then, like any match; the preview shows the new text's line breaks as ↵).
- Same file rules as the index (gitignored files included unless Settings says to skip them, the libraries only with "Include libraries"), except that a search limited to a folder always includes the libraries in it.
- "Find Usages" and "Go to Implementation" results (topic editor) also appear in the Text tab as a fixed list that typing does not change.
- Searching inside one file: "Find in File" (⌘F) and "Replace in File" (⌘R) in the editor (topic editor).

## Replace in Files

- "Replace in Files" (⌘⇧R; or the "Replace" chip in the Text tab) adds a "Replace with ($1 for a group with Regex)" box and a "Replace All (N)" button. Each match row shows a preview: the old text struck through in red, the new text in green. Each file heading and each match has a checkbox: untick a file or a match to leave it as it is. "Replace All (N)" counts the matches left ticked.
- (0.9.1) Files that may hold secrets are found by the search (finding a setting in `.env` is common) but start unticked, their heading saying "may hold secrets: tick to replace": `.env` and every `.env.*` (also `*.env`), keys and certificates (`*.key`, `*.pem`, `*.p12`, `*.pfx`, `*.jks`, `*.keystore`, `*.ppk`, `*.gpg`, `*.asc`, `id_rsa`, `id_ed25519` and the other SSH keys), `.npmrc`, `.pypirc`, `.netrc`, `.htpasswd`, Composer's `auth.json`, `credentials*`, files with "secret" in the name, `*.tfvars`. A tick from the user is kept for that search and replaces there like any file.
- Replace All works only when the search is finished ("Wait for the search to finish first"). Open files are changed in their editor (unsaved edits kept; the whole change in one file is one ⌘Z there; saved like any edit). The other files are changed where the project is (another machine changes its own files), each checked against the file as it is then: a match that changed meanwhile is left alone and said ("not replaced: …"). The message "Replaced N matches in M files" has an "Undo" button that puts those files back (a file changed again since is left as it is and said); Undo works for 10 minutes after the replace ("This replace can no longer be undone (only for 10 minutes after it)"), and only for replaces that changed less than 16 MB of files. Matches over 4 KB are left as they are and said ("N matches too long to replace (over 4 KB)").
- In a project on another machine the replace runs there and changes only files inside the project (no `..`, no link leading out of it). Each device's searches and undos are its own: another member connected to the same machine cannot read, stop or undo them.
- With Regex, `$1`, `${name}` in the replacement are the match's groups.
- (0.9.1) "AB" Preserve case (⌥P, next to the Replace box, tooltip "Preserve case (⌥P): User → Account, USER → ACCOUNT"; kept while Tern runs; as VS Code's AB and JetBrains' "Preserve case"): each match's replacement takes the match's case: all capitals (`USER` → `ACCOUNT`), all small (`user` → `account`), a capital first letter (`User` → `Account`), and `snake_case` / `kebab-case` part by part when the match and the replacement have as many parts (`User_Name` → `Account_Id`). With Regex the groups are put in first, then the case. Worked out where the project is, so the preview shows what will be written.

## Switch Project

- "Switch Project" (⌘⌥P): popup "Switch project" listing open projects with color dot, name, folder, state ("Claude working" pulsing when a session of it is working, else "Active" for the current project, else "Sleeping" with a moon) and a number key 1–9. Press a number to switch directly, or ↑↓ and Enter; hovering selects. The last row "Open folder…" opens a folder picker to add a project.
- (0.9.3) "Next Project" (⌃⌘→) and "Previous Project" (⌃⌘←) go straight to the next or previous project tab at the top, in their order, wrapping around (Go menu too). In the VS Code preset they are ⌃⌘] / ⌃⌘[ (VS Code's ⌃⌘→ moves the editor to the other group).
- Clicking a project tab in the title bar also switches.
- "Open Folder…" has no default key (run it from Find Action, or give it a key in Settings → Shortcuts); it opens the macOS folder picker directly and adds the folder as a project (or switches to it if open).

## Back, Forward, Go to Line, declarations

Moving inside code (Back / Forward, Go to Line, Go to Declaration, Go to Implementation, Find Usages, Next / Previous Error) is in topic editor.

## What Claude can do

- Open Search Everywhere or any tab for the user with tern_action (SearchEverywhere, GotoFile, GotoClass, GotoSymbol, RecentFiles, GotoAction, FindInPath, ReplaceInPath) or tern_open `{"view": "search"}`; open a project switcher with tern_action Tern.SwitchProject. These only show the popup; Claude cannot type into it.
- For its own searching Claude uses its normal tools (Grep, Glob); to show a result to the user it opens the file at the line with tern_open.

- (0.10.1) Find in Files that finds nothing while a filter is on says so next to "No results": "with Aa · W · .* · <file mask>" and "Clear" (it takes them all off and searches again). The filters stay from one search to the next until Tern restarts.
- (0.10.1) Menus opened at a point (the file tree's right-click and ⋯, a breakpoint's, a run arrow's, the database pickers) move to stay inside the window; a very long one scrolls.

- (0.10.1) Characters nobody sees (a zero-width non-joiner from Shift+Space on a Persian keyboard, a byte order mark, direction marks, control characters) are dropped from the File mask, and from the two ends of what is searched for: a mask of only those looked empty in its box and hid every result. Inside the search text they stay (Persian words need them).
- (0.10.1) With Settings → Editor → "Skip files listed in .gitignore" on, a Find in Files with no results says ".gitignore files skipped (Settings → Editor)".
