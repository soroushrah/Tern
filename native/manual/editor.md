# The editor

The editor shows the project's open files as tabs with a code editor (syntax highlighting, find / replace, multiple cursors, folding) plus Tern's line commands (comment, duplicate, delete, move, join, extend selection), saving and auto-save, reformatting with the project's formatter, and language-server features (completion, hover, go to declaration / implementation, find usages, rename, parameter info, error underlines, quick fixes, Problems) for every language with a language helper (PHP, TypeScript / JavaScript, Vue, Python, Go, Rust, Java, C / C++, CSS, HTML, JSON, YAML, shell…), plus File Structure and breadcrumbs without one. Shortcut keys below are Tern classic's (the keys of a user from before 0.8.2); a new install has the VS Code preset, and JetBrains, Sublime Text and Zed presets exist (settings topic, Shortcuts: e.g. VS Code F12 Go to Declaration, ⇧F12 Find Usages, F2 Rename, ⌃G Go to Line, ⌘D Select Next Occurrence, ⌥↑/⌥↓ Move Line). The user can change every key in Settings → Shortcuts, and tern_help topic "shortcuts" has the current ones. The menu bar has them all too: File (… Close Tab, Reopen Closed Tab), Edit → Find (Find…, Replace…, Find in Files…, Replace in Files…, Select Next Occurrence, Select All Occurrences), Go (Find Action…, Search Everywhere…, Go to File… / Class… / Symbol… / Line…, File Structure…, Recent Files…, Recent Locations…, Switcher (recently used tabs)…, Back, Forward, Go to Definition, Peek Definition, Go to Implementation, Go to Type Declaration, Find Usages, Call Hierarchy, Go to Test, Toggle Bookmark, Show Bookmarks…, Next / Previous Problem, Previous / Next Tab, Switch Project…, Previous / Next Project), Code (Quick Fix…, Rename…, Reformat Code, Organize Imports, Comment Line, Comment with Block Comment, Duplicate Line, Delete Line, Move Line Up / Down, Join Lines, Add Cursor Above / Below, Extend / Shrink Selection, Select All Occurrences, Add Cursors to Line Ends, the submenu Change Case and Lines (Toggle Case, Transform to Uppercase / Lowercase / Title Case, Sort Lines, Transpose), Basic Completion, Parameter Info, Quick Documentation, Fold, Unfold) and View (Split Right, Split Down, Move Tab to Other Group, Close Group, Hide All Panels (zen), Toggle Project Panel, Reload Page), each with the key of the preset in use.

## Opening files

- Click a file in the tree, pick it in Search Everywhere / "Go to File" (topic search), or Claude opens it with tern_open (`{"path": …, "line": N}`).
- (0.9.3) The file tree follows the open file (Settings → Editor → "Always select opened file", on by default): opening a file or switching tabs opens its folders in the tree and scrolls to it, highlighted. Folders you close stay closed until another file is opened there. The target button in the tree's header (tooltip "Select Opened File"), "Select Opened File" in the tree's ⋯ menu, or the action "Select Opened File (in the file tree)" in Find Action do it once, also when the setting is off.
- Opening a file switches the center back to the Editor (from Review, Databases, Docker or Web), brings the files back if Claude was taking the middle, focuses the editor and adds a tab.
- (0.18.2) A text file of any size opens. Up to 5 MB everything is on; a larger one says so in the status bar ("Large file" or "Read only"): see "Large files" below. A text file that is not UTF-8 opens on a card.
- Files that are not text never open in the editor. Tern knows a file's kind by its name (about 450 extensions and names), else by its first 8 KB (a zero byte or bytes that are not UTF-8: not text). A picture Tern can draw (PNG, JPG, GIF, WebP, BMP, ICO, TIFF) opens in its tab as an image view (fitted to the tab) with its kind, size and the buttons below. Every other file that is not text (audio, video, archives, fonts, PDF and Office documents, programs, databases…) opens in its tab on a card: its badge, name, kind and size, a line on what to do, and "Quick Look" (macOS Quick Look plays media, lists archives, shows documents), "Open with Default App" ("No app opens this kind of file" when none does), "Reveal in Finder", and "Open as Text Anyway" when its content is text after all (e.g. a .dat of numbers). SVG opens as text. A name that says text but content that is not (a Keynote .key, a pickle, a program called build) opens on the card too (it says why: "Not UTF-8 text"), never only an error, also after a restart. A picture Tern cannot draw (damaged, or a format it does not read such as AVIF) says "Tern cannot draw this picture (damaged, or a format it does not read): Quick Look or its app can." with the same buttons; pictures over 30 MB open on the card. Pictures and cards follow the disk (changed: drawn again; deleted: the tab is struck through) and keep their tab after a restart or a rename. Quick Look opens one window: Space again (or Quick Look of the same file) closes it. With a picture or card in front the editor's keys do nothing and ⌘S saves nothing. A file of another machine that is surely not text by its name (audio, video, archive, font, document, program, picture) shows the card with "Download Here" (into the downloads folder of Settings → Files, never over a file there; see files topic), "Download to…" (asks where) and "Open as Text Anyway"; other names are asked for as text as before. There is no hex view. Claude: tern_open of such a file shows its card or picture and answers "Shown <file> (Audio, 4.1 MB): it is not text…"; tern_view says "File in front: <file> (kind, size, shown on a card, not text…)"; to play, unpack or convert one, Claude uses its shell (open, qlmanage, ffprobe, unzip…).
- After a restart the tabs come back; each file is read when its tab is first shown (a file that is not text comes back as its picture or card).
- With no file open: "No file open" / "Press ⇧ ⇧ to search, or pick a file in the tree".

## Tabs

- Each tab: file badge, name, a clay dot when Claude changed the file, an amber dot when it has unsaved edits (shown only when it has no clay dot), and × to close.
- Closing a tab with unsaved edits saves them first; there is no "discard changes?" question.
- ⌥-click on a tab's × closes all other tabs.
- Drag a tab onto another to reorder. (0.12.0) Drag it out of the tab bar: the file gets a window of its own (it is no longer a drag to Finder; drag the file from the tree for that); right-click a tab: "Move Tab to New Window", "Close Tab". Topic app: Tabs and panels in windows of their own.
- "Close Tab" (⌘W) closes the active tab. "Previous Tab" (⌘⇧[) and "Next Tab" (⌘⇧]) switch tabs, wrapping around at the ends. (0.9.3) They switch the tabs of where you are: the terminal's tabs when a terminal has the keyboard, the Claude sessions when Claude's message box has it, the database tabs in Databases, the pages in Web, else the open files.
- Above the code: breadcrumbs with the file's path relative to the project, then (0.8.4) the symbols that hold the
  cursor (for example `Cart › total`, each with a kind letter: C class, I interface, f function, m method, K constant,
  p property, # heading). A tap on one goes to its line (Back comes back). They come from Tern's own structure
  reader (see File Structure), so they work without a language server and on remote projects.

## Tabs, places and the split editor (0.9.1)

Each has the keys of your preset (Settings → Shortcuts); every one is in
the menu bar and in Find Action, so it works by a tap too.

- "Reopen Closed Tab" (File menu; ⌘⇧T in VS Code, Zed and Sublime Text; no key in JetBrains and Tern classic, where
  ⌘⇧T is Go to Test): the tab closed last comes back with its cursor where it was; again: the one before (up to 30
  per project, while Tern runs). A file deleted since is skipped; none left: "No closed tab to reopen".
- "Switcher (recently used tabs)" (⌃Tab in every preset; ⌃⇧Tab backwards; Go menu): a list of the open tabs, the
  most recently used first, with the previous one chosen. Hold ⌃ and press Tab again to move down (⌃⇧Tab up), let ⌃
  go to open the chosen tab. From the menu or Find Action (⌃ not held) the list
  stays open: ↑ ↓ and Enter, or a tap. Esc closes. (In the VS Code, Zed and Sublime Text presets Recent Files has no
  key now: ⌃Tab is the switcher there, as in those editors; Recent Files is in the Go menu.)
- "Recent Locations" (⌘⇧E in JetBrains and Tern classic; none in VS Code, Zed and Sublime Text, where ⌘⇧E is the
  Explorer): a popup of the places Back / Forward knows (file, line and that line's text), the newest first, the one
  before where you are chosen; Enter or a tap goes there. Lines of files not open are read where the project is (the
  other machine for a remote project). None yet: "No recent locations yet: they come from Back / Forward".
- The split editor: "Split Right" (⌘\ in VS Code and Zed, ⌥⌘2 in Sublime Text) and "Split Down" (⌘K ⌘\ in VS Code,
  ⌘K ↓ in Zed, ⌥⇧⌘2 in Sublime Text; JetBrains and Tern classic have no keys: View menu) put the open file in a new
  editor group beside (or below) this one, with its own tabs; the new group gets the keyboard. The file moves there
  when this group has other tabs (this group then shows its most recently used other tab), so both groups are live
  editors. Two or three groups at most ("Three groups at most: Close Group first"). The group with the keyboard has a
  clay outline; files opened from the tree, Search Everywhere, Claude or a jump open in it. A press anywhere in
  another group (a tab, the code) gives that group the keyboard. A file shows in one group at a time: when two groups
  have the same file as their tab, the one without the keyboard says "<file> is shown in the other group" with "Show
  Here". "Move Tab to Other Group" (⌃⌘→ in VS Code) moves the open file to the next group (not split: into a new group
  to the right; a lone tab: "Only one tab: Split Right shows it in a second group"). "Close Group" (⌘K W in VS Code,
  ⌥⌘1 in Sublime Text) closes the group with the keyboard: its tabs join the group next to it (no tab closes). A group
  whose last tab closes goes away; one group left is no split. The groups and their tabs are kept with the project
  (also after a restart).
  (0.15.0) Each group's tabs are a tab bar like every other (topic app, "Tab bars"): drag a tab along its group's bar
  to sort it (it is lifted and follows the pointer), onto the other group's bar to move it there (that group shows it
  and gets the keyboard), out of the bar into a window of its own, or onto a window's
  bar. A group a drag leaves empty stays until the drag ends (the tab may go back), then closes.
- "Hide All Panels (zen)" (⌘⇧F12 or ⌃⌥Z in JetBrains and Tern classic, ⌘K Z in VS Code, ⇧Esc in Zed; View menu):
  only the editor (the file tree, Claude, the terminal and the left rail hidden). Esc (when nothing else is open),
  the same key again, or the "Show Panels (Esc)" button at the bottom right brings them back as they were. Showing
  one panel yourself meanwhile ends it (the others stay hidden).
- "Toggle Project Panel" (⌘1; ⌘B in VS Code and Zed): the file tree on and off (View menu too).
- "Go to Test" (⌘⇧T in JetBrains and Tern classic; VS Code, Zed and Sublime Text have no key: Go menu): the open
  file's test by the usual names (FooTest.php / FooTests / FooSpec for PHP, Java, Kotlin, C#, Swift; foo.test.ts and
  foo.spec.ts for JS / TS / Vue / Svelte, also under `__tests__`; foo_test.go; test_foo.py and foo_test.py (also in a
  tests/ folder that mirrors the code's); (0.9.1) a Rust file with no test file of its own goes to its `#[cfg(test)] mod
  tests` (Rust keeps unit tests in the file);
  foo_spec.rb; foo_test.exs; a Rust file under `tests/`), anywhere in the project: the same folder first, then the
  folder that mirrors it (app/Models ↔ tests/Unit/Models, src/main/kotlin/a ↔ src/test/kotlin/a). From a test it goes
  back to the file it tests. Several: a list to choose from ("Choose a test"). None: "No test found for <file>" ("No
  tested file found…" from a test; a language without a convention: "No test naming convention for <file>"). Tern
  does not make a test file. The project's files are listed where the project is (another machine's: there), off the
  window's thread.
- Bookmarks in code: "Toggle Bookmark" (F3 or ⌃⌥M in JetBrains and Tern classic; Go menu, Find Action) puts a blue
  mark in the gutter on the cursor's line, or takes it away ("Bookmark on line N"). The mark follows its line as you
  edit (lines typed above move it down). "Show Bookmarks" (⌘F3 or ⌃⌥⇧M) lists the project's bookmarks with each
  line's text (read where the project is for files not open); Enter or a tap goes there, ✕ removes one. None yet:
  "No bookmarks yet: Toggle Bookmark puts one on the cursor's line". They are kept with the project (in this Mac's
  saved state, like its tabs). VS Code, Zed and Sublime Text have no default keys for them. (These are not the Web
  panel's bookmarks of the Bookmarks menu.)

## Syntax highlighting

Highlighted (tree-sitter grammars built into Tern): PHP, HTML (also Blade, XML, Vue, Astro and EJS files), Java, Kotlin
(also `.kts`), JavaScript (`.js .jsx .mjs .cjs`), TypeScript (`.ts .mts .cts`), TSX, Python, Rust, Go, C, C++ (also
`.h .hpp .cc .mm`), C#, Ruby (also Gemfile, Rakefile, Podfile…), Swift, Svelte, Lua, Zig, Elixir, ERB, GraphQL,
Protocol Buffers, CMake (CMakeLists.txt), Makefile (also `.mk`), Diff / patch, JSON (also `.jsonc .json5`,
tsconfig.json), Markdown, YAML, SQL, TOML (also Cargo.lock, poetry.lock), CSS (also SCSS and Less), and shell syntax for
`.sh .bash .zsh`, `.env` files (`.env.local`…), `.properties` and Dockerfiles. Everything else is plain text. A grammar
costs memory only while a file of its language is open. The status bar names the language ("Go", "C#", "SCSS",
"Dockerfile", "Makefile"…). Font size: Settings → General → "Editor font size" (12–18).

## File Structure (0.8.4)

"File Structure" (⌘F12 in Tern classic and JetBrains, ⌘⇧O in VS Code and Zed, ⌘R in Sublime Text; also ⌃⌥F, Find
Action and the menus) opens a popup "File Structure — <file>" with the current file's classes, interfaces, enums,
functions, methods, constants and properties, nested under what holds them (Markdown: its headings by level), each
with its line. The symbol at the cursor is selected. Type to filter ("Type to filter: a class, a function…", fuzzy
like Search Everywhere); ↑ ↓ and Enter, or a tap, go there (Back returns). Without symbols: "No structure found in
this file…". Languages: PHP, JavaScript / TypeScript (also Vue / Svelte files), Python, Go, Rust, Java, Kotlin, C /
C++, C#, Ruby, Swift and Markdown. Strings and comments never count as blocks; in Rust, C / C++, Java, Kotlin, Go,
C# and Swift `'` is a character (`'{'`, `'\n'`) and Rust's lifetimes and labels (`'a`, `'static`, `'outer:`) are not
strings. It is Tern's own reader (no language server needed): instant, read off the
window's thread, and for a project on another machine read on that machine (the file as saved there, or your
unsaved text).

## Edit commands and documentation by a tap (0.7.2)

- Find Action (⌘⇧A) lists Undo, Redo, Cut, Copy, Paste and Select All (the Edit menu's commands): they act where
  the cursor was when Find Action opened (the file, the message box, any text box; "Nothing to act on" otherwise).
  It also lists Close Other Tabs, and shows every action (no longer only the first 30). Find, Replace and Go to Line
  started from it open as with their keys.
- (0.18.1) A language helper that stops taking what is typed (it hangs) is ended and started again by itself, with the open files as they are then; typing never waits for it.
- Quick Documentation (⌃J, or Find Action): what the language server says about the symbol at the cursor (what a
  mouse hover shows), in a popup a tap closes.

## Snippets, live templates and Surround With (0.9.1)

Snippets are JSON (`prefix`, `body`, `description`, `scope`; bodies with `$1`, `${1:placeholder}`, `${1|one,two|}`, `$0` and variables: `$TM_FILENAME`, `$TM_FILENAME_BASE`, `$TM_DIRECTORY`, `$TM_FILEPATH`, `$RELATIVE_FILEPATH`, `$TM_SELECTED_TEXT`, `$TM_CURRENT_LINE`, `$TM_CURRENT_WORD`, `$TM_LINE_NUMBER`, `$CLIPBOARD`, `$WORKSPACE_NAME`, `$CURRENT_YEAR`, `$CURRENT_MONTH`, `$CURRENT_DATE`, `$CURRENT_HOUR`…, `$UUID`, `$RANDOM`, `$LINE_COMMENT`, `$BLOCK_COMMENT_START`; an unknown variable is written as its name, to type over; transforms are ignored). Three sources, yours first:
- yours: Settings → Snippets (per language, kept with Tern's settings);
- the project's: `.tern/snippets/*.json` (0.18.1; share them in git), and the `.vscode/*.code-snippets` it may already have (only read; its own win on the same name); read on the machine that has the project, again after 30 s. A file is `{ "Log a value": { "prefix": "logv", "body": ["console.log($1);"], "description": "…", "scope": "javascript,typescript" } }`;
- built-in sets, small and standard: PHP (php, class, fun, pubf, if, foreach, try), Laravel (Route::get, validate, dd, col), Blade (b:if, b:foreach, b:extends, b:section, b:csrf), JavaScript / TypeScript (log, function, if, ifelse, for, forof, trycatch, import, settimeout; interface, type), React (rfc, useState, useEffect), Python (def, class, if, for, while, try, with, main), Go (func, main, if, iferr, for, forr, struct), Rust (fn, pfn, struct, impl, test, if, for, match, println), Java (psvm / main, sout / sysout, fori, iter / foreach, if, try, class), Kotlin (main, fun, class, data, if, for, try, when), HTML (! / html:5, link:css, script:src, a, img, div; in .html, Blade, Vue and Svelte files, not in plain PHP files), CSS (media, flex, grid, keyframes), Markdown (bold, italic, code, codeblock, link, image, heading2).
Using them:
- Completion lists the snippets whose prefix starts with the word being typed, after the language helper's items ("name (snippet)", with the body as its documentation); picking one inserts it.
- Tab right after a prefix (as a word: "elif" is not "if"; a prefix that starts with a sign, such as "!" or "@if", only at the start of a word or after a space or bracket: "Hello!" is not "!") expands it, also while the suggestion list is open, unless you moved to another row there.
- The clipboard is read only when the snippet uses `$CLIPBOARD`. A placeholder inside itself (`${1:x$1}`) is left out; placeholders nested more than 32 deep are plain text and an expansion stops at 256 KB, so a project's snippet file can never hang the editor.
- "Insert Live Template…" (⌘J in Tern classic, JetBrains, Sublime Text and Zed keys; Code menu, Find Action) lists every snippet of the file: type to filter (prefix first, then names), ↑ / ↓, Enter or a tap inserts; a selection becomes `$TM_SELECTED_TEXT`.
- Inside a snippet the places are framed (the current one in the accent colour); Tab goes to the next (0.18.2: while the suggestion list is open Tab first takes its row), ⇧Tab to the previous, the places of one number are typed together (several cursors), `$0` (or the end) is the last stop and ends it; Esc ends it, and so does moving the cursor out (Tab is Tab again). A place with choices shows "Choose:" and a button per choice (a tap writes it and goes on).
- Lines of a snippet start with the line's indentation; its tabs become the file's indent (a tab, or the smallest indentation the file uses, 4 spaces when none).
- "Surround With…" (⌘⌥T in Tern classic and JetBrains keys; Code menu, Find Action) wraps the selection: the file's snippets that use `$TM_SELECTED_TEXT` (if, for, foreach, try / catch, while, with, @if, a div…), "Region" (a foldable `#region` / `// #region` / `<!-- #region -->` per language) and, in markup files, "Tag" (`<div>…</div>`, both names typed together). Whole lines are wrapped with their indentation kept; a part of one line is wrapped where it is; with no selection the current line is.

## Large files (0.18.2)

| File | How it opens |
|---|---|
| up to 5 MB | everything on |
| "Large file": 5 to 20 MB, or with a line over 1 MB | edited and saved as always, as plain text: no colours, File Structure, ▶ marks, language help, change bars or reformatting |
| "Read only": over 20 MB (any size), or 5 MB and more with very many lines or a line over 1 MB | scroll, Go to Line (⌘L), search (⌘F), select and copy (32 MB at once); only the part in view is read, so 2 GB opens as fast as a small file |

- Auto-save writes a large file when you pause for 5 seconds (30 on another machine), at least once a minute while you type; ⌘S at once.
- A file that grows (a log): new lines appear by themselves, and the view stays at the end when it was there. Line numbers show once the lines are counted (a second or so per GB).
- Search in a read-only file goes through the whole file in the background; the count says "9999+" when there are more. There is no regex or replace in it: Find in Files has regex and searches files of any size; Replace leaves files over 20 MB as they are.
- An open file that grows past what the editor takes goes on read only, at the same end; with unsaved edits you are asked first, like any file changed on disk.
- A Tern on the other machine older than 0.18.2 opens files up to 5 MB only, and says so.
- Claude: tern_open and tern_view work with both; to change a read-only file Claude uses its shell.

## Saving and auto-save

- "Save" (⌘S; ⌘S always saves, even if the user rebinds the action) saves the active file only (despite its id SaveAll), shows "Saved", tells the language server and refreshes git. If "Reformat on save" is on (Settings → Editor) an explicit ⌘S also reformats.
- Auto-save (Settings → General → Auto-save, on by default) writes a file within 0.9 s of an edit, also while you go on typing (a large file: at a pause, see above), and also saves every unsaved file when Tern's window loses focus, before a message is sent to Claude, and on quit.
- With auto-save off none of that happens: files are written only by ⌘S or when their tab closes, and Claude (which reads the disk) does not see unsaved edits. Before an update installs, Tern saves every file regardless.
- (0.18.2) A file that changed on disk since the editor read it is never written over unseen, whoever saves: ⌘S, auto-save, Reformat, Organize Imports, closing its tab, before Claude reads the project. The same for a file that is no UTF-8 text any more (then "Load Disk Version" says why it cannot be shown and the question stays). The bar with "Load Disk Version" and "Keep Mine" comes first (⌘S once more is Keep Mine). Without edits ⌘S writes nothing: it shows what is on disk, or the bar stays. It is above every editor: a tab, each group of a split, Review's "Edit file"; and it follows a file that is renamed.
- (0.18.1) **A file that cannot be saved** (a full disk, no permission, its folder gone) stays open, whatever closes it: its tab's ×, Close Other Tabs, its project, a window; the toast says why ("<file> is not saved: <why>") and quitting asks. A bar over it says "Not saved: <why>" with "Try Again" and "Discard Changes" (back to the saved text; then the tab closes). What was in the file on disk stays. An update waits too ("1 file is not saved, here or on another machine. Save or discard the changes, or quit Tern, then try again."). The same for a file another machine could not write: closed meanwhile, it opens again with your text.
- Files changed on disk by someone else (Claude, git, a checkpoint restore, the formatter, a rename) reload in the editor (the cursor and the place in view stay) unless they have unsaved edits there; then the editor keeps the user's version and shows a bar "This file changed on disk, and you have unsaved edits." with "Load Disk Version" and "Keep Mine". A file deleted on disk while open has its tab name struck through and a bar "This file was deleted on disk. Saving (⌘S) puts it back." (topic files: changes made outside Tern, Reload All from Disk ⌥⌘Y).

## Back and Forward

"Back" (⌘⌥←) and "Forward" (⌘⌥→) move through the history of places (file and cursor position) visited by opening files and jumping: every jump is a place of its own, also inside the same file (Go to Line, go to definition, a usage, a search hit, a symbol lower in the same file come back with ⌘⌥←); moving on the same line only updates the place. At most 200 places are kept. In a project on another machine Back to a file that is not open any more opens it at the place when it arrives.

## Go to Line

"Go to Line" (⌘L) opens a small box "Line[:column]" ("Enter to go · Esc to close") for the active file.

## Find in File and Replace in File

- "Find in File" (⌘F) opens the editor's own search panel in the active file; "Replace in File" (⌘R) opens it with replace.
- ⌘F searches what you are in (0.18.2): the Claude chat, a Markdown preview, a web page, a database console (in a table's tab: its filter), the containers or agents search. In a picture, a PDF, Review and a terminal it does nothing; it never takes you to another view. With no file open it searches the conversation (topic chat).
- Searching all files: "Find in Files" (⌘⇧F; in the editor too) and "Replace in Files" (⌘⇧R) (topic search).

## Line commands

These act only in the Editor view on the active file:
- "Comment Line" (⌘/): toggles line comments on the selected lines with the language's marker: `# ` (Python, shell, YAML, TOML, .env, .properties), `-- ` (SQL), `<!-- … -->` (HTML, XML, Blade, Vue, Markdown), `/* … */` (CSS), `// ` for everything else. If every non-blank line is already commented it uncomments; comments go at the smallest indentation.
- "Duplicate Line (in the file tree: the files)" (⌘D): without a selection, inserts a copy of the current line below it; with a selection, inserts a copy of the selection right after it. When the file tree has focus the same key duplicates the selected files instead (topic files).
- "Delete Line (in the file tree: files to the Trash)" (⌘⌫): deletes the line(s) the cursor or selection is on. When the tree has focus it moves the selected files to the Trash instead (topic files).
- "Move Line Up" (⌥⇧↑) / "Move Line Down" (⌥⇧↓): swaps the current line with the one above / below.
- "Move Statement Up" (⌘⇧↑) / "Move Statement Down" (⌘⇧↓): currently the same as moving the line (no statement detection).
- "Join Lines" (⌃⇧J): joins the next line (its leading spaces removed) to the current one with a space.
- "Extend Selection" (⌥↑): grows the selection step by step: the word, then the inside of the enclosing brackets or quotes (`()`, `[]`, `{}`, `""`, `''`, backticks), then including the brackets, then the whole line, then the whole file. "Shrink Selection" (⌥↓) steps back through the same steps.
- "Select Next Occurrence" (⌃G): first selects the word at the cursor; each further press adds the next match (wrapping to the top) as an extra cursor, so typing edits all of them.
- "Fold" (⌘-) / "Unfold" (⌘=): folds / unfolds the innermost foldable block at the cursor.
- "Add Cursor Above" (⌘⌥↑) / "Add Cursor Below" (⌘⌥↓): another cursor on the line above / below each cursor (Sublime Text preset ⌃⇧↑ / ⌃⇧↓; in the JetBrains preset also double-tap ⌥ and hold it, then ↑ / ↓). ⌥-click adds a cursor where you click, ⌥⇧-drag selects a block. "⌘-click in code" (Settings → Shortcuts) can make ⌘-click add a cursor too instead of going to the definition.
- "Next Error" (F2) / "Previous Error" (⇧F2): jumps to the next / previous diagnostic (wrapping); none: "No problems in this file".
- (0.9.1) "Comment with Block Comment" (⌘⌥/ in Tern classic, JetBrains and Sublime Text; ⇧⌥A in VS Code and Zed): wraps
  the selection (no selection: the cursor's line without its indentation) in the language's block comment, or takes
  the comment around it away: `/* … */` (JS / TS, PHP, CSS / SCSS / Less, SQL, Rust, Go, C / C++, C#, Java, Kotlin,
  Swift…), `<!-- … -->` (HTML, XML, Vue, Svelte, Markdown), `{{-- … --}}` (Blade), `"""…"""` (Python), `--[[ … ]]`
  (Lua). On an empty line it inserts an empty comment with the cursor inside. A language without block comments
  (shell, YAML, TOML, Ruby, JSON…) says "This language has no block comments: Comment Line (⌘/) comments each line".
- (0.9.1) "Select All Occurrences" (⌘⌃G in Tern classic, JetBrains and Sublime Text; ⌘⇧L in VS Code and Zed; also
  Edit → Find): a cursor on every occurrence of the selection, or (no selection) of the word at the cursor as a whole
  word; typing edits them all. The toast says how many ("3 occurrences of “let”").
- (0.9.1) "Add Cursors to Line Ends" (⌥⇧G in Tern classic and JetBrains, ⇧⌥I in VS Code, ⌘⇧L in Sublime Text): a cursor at the end of every line the selection
  touches. Without a selection: "Select some lines first: a cursor goes to the end of each".
- (0.9.1) Multiple cursors by mouse: ⌥-click adds a cursor; in the JetBrains preset ⌥⇧-click adds one
  too. ⌥-drag (or ⌥⇧-drag outside the JetBrains preset) selects a column (box). Esc goes back to one cursor.
- (0.9.1) Change case and lines (Code → Change Case and Lines, Find Action): "Toggle Case" (⌘⇧U in Tern classic and
  JetBrains: uppercase when the selection has a lowercase letter, else lowercase; no selection: the word at the
  cursor), "Transform to Uppercase", "Transform to Lowercase", "Transform to Title Case" (no keys),
  "Sort Lines" (the selected lines, or the whole file without a selection; case-insensitive), "Transpose" (⌃T in VS
  Code, Zed and Sublime Text, as in macOS text: the characters on both sides of the cursor change places; at a line's
  end the two before it). Each is one ⌘Z.

## Reformat Code

"Reformat Code" (⌘⌥L) saves the file and runs the project's formatter: Pint (PHP), Prettier (JS / TS / CSS / HTML…), ruff or black (Python), rustfmt (Rust). (0.18.2) Prettier is set up by Tern itself (it needs Node); a language's own formatter that is missing is offered in a card. Then the file reloads and a toast says "Formatted with <tool>", or shows the error (first 140 characters). "Reformat on save" (Settings → Editor, off by default) does it on every ⌘S. In a project on another machine (another Mac, a Tern Server, a codespace) the toast says "Formatting on the other machine…": the save goes there first, the formatter of that machine runs there (never on this device), and the editor shows the formatted text (if you typed meanwhile, your text stays; saving it then asks which version to keep).

(0.8.4) When the project has no formatter of its own (no `vendor/bin/pint`, no project Prettier…; asked where the
project is) and the file's language helper can format (gopls, clangd, jdtls, PHPantom, the CSS / HTML / JSON / YAML
helpers…), Reformat Code formats with the helper instead: the edits go into the editor (one ⌘Z, nothing saved behind
it) and the toast says "Formatted with <helper>" or "Already formatted (<helper>)". Otherwise it sets up Tern's
formatter as before.

(0.9.1) Go, Rust and Python formatters, the standard way and from the project's own config: Go → gopls's formatting
(gofmt), as above; Rust → rustfmt (reads rustfmt.toml, the crate's edition); Python → the project's virtualenv's Ruff or
Black first (`ruff format` reads ruff.toml / `[tool.ruff]`), Black first when the project configures only Black
(`[tool.black]`), then Ruff or Black on PATH, then the Ruff helper Tern set up (below). golangci-lint reads .golangci.yml
(Run tasks, and after a save: Language helpers). (0.9.1) "Reformat on save" formats a file Tern has no formatter for (Go, C / C++, Java, Kotlin…) with its
language helper too, and saves it again (before: "No formatter for this file type"; so with "Reformat on save" already
On, these files now change on ⌘S as well). The helper is given the file's own indentation: the project's `.editorconfig` (`indent_style`, `indent_size` / `tab_width`, the nearest file wins, `root = true`
stops; read where the project is), else what the file's lines use (tabs, or the common step of spaces), else 4 spaces.
gofmt always uses tabs. If you type while the helper works, its answer is dropped (it was for the older text) and a
toast says "Not reformatted: the file changed while its language helper was working. Save again to reformat it"; the
same for Organize imports on save.
- "Organize imports on save" (Settings → Editor, off by default): an explicit
  ⌘S first asks the file's language helpers for Organize Imports (gopls; Ruff's `source.organizeImports.ruff`), applies
  it in the editor and saves again, then reformats when "Reformat on save" is on. No helper that can: only the reformat.
- "Rust: check with Clippy" (Settings → Editor, off by default): rust-analyzer checks with `cargo clippy` instead of
  `cargo check` (its `check.command`), so Clippy's lints show as errors and
  warnings when you save. Changing it starts the project's rust-analyzer again.

## Run from the gutter (0.9.1)

A ▶ beside runnable code:
- Go: `func main()` of a `package main` file; in `_test.go` files `func TestXxx(t …)`, `BenchmarkXxx`, `ExampleXxx()`,
  `FuzzXxx` (not TestMain, not `Testing…`).
- Rust: `fn main` of a program's first file (src/main.rs, src/bin/, examples/); every `#[test]` function (also
  `#[tokio::test]` and other `…::test`, `#[rstest]`, `#[test_case(…)]`), `#[bench]`; and a test module (`#[cfg(test)]
  mod tests`, or any module holding tests): all its tests.
- Python: `if __name__ == "__main__":`; in test files (test_*.py, *_test.py) `def test_…` and `class Test…` with its
  `test…` methods (pytest); in any file a `unittest.TestCase` class and its `test…` methods.
- A tap on the ▶ (or right-click) opens its menu: "Run '<name>'", "Debug '<name>'", and for Go tests "Run '<name>' with
  Coverage" (`go test -cover`). The menu's first line is the file and line, with "passed last time" / "failed last
  time" / "No test ran last time". A tap on the line number next to it still adds a breakpoint; a line with a breakpoint (or where the debugger
  stopped) shows the debugger's mark instead of the ▶ (they share the gutter's icon column).
- Run saves the files, then runs just that test in a terminal tab named after it, with the project's runtimes:
  - Go: `go test -v -run '^TestAdd$' ./calc` (benchmarks `-run '^$' -bench '^BenchmarkAdd$'`), `go run ./cmd/api`; in
    the module's folder (`cd svc && …`) when go.mod is not at the root.
  - Rust: `cargo test --package <p> --lib -- net::client::tests::adds --exact` (the module path from the file's place:
    src/net/client.rs is `net::client`; `--bin <name>`, `--test <file>`, `--example`, `--bench` for those targets, and
    `--bin <name>` for a module of the program (src/main.rs says `mod cli;`, src/lib.rs does not) in a crate that has
    both; a test module without `--exact`), `cargo run --package <p> --bin <name>`; from the workspace's root, or in the crate's
    folder when the project's root has no Cargo.toml.
  - Python: pytest `python -m pytest -rA tests/test_math.py::TestMath::test_add` (the project uses pytest, the file
    imports it or has plain test functions); unittest `python -m unittest -v tests.test_math.TestMath.test_add`;
    Django's `python manage.py test -v 2 shop.tests.OrderTests.test_total`; a main `python app/main.py`. The Python is the
    virtualenv's (as Run tasks).
- When the run ends, each test's ▶ in that file shows how it did: a ▶ with a check (green) passed, a ▶ with a cross (red)
  failed, a grey ▶ ran but no test ran (none matched, or the test is ignored / skipped: cargo's "0 passed … filtered
  out" or `... ignored`, Go's "no tests to run" or `--- SKIP`, pytest's "no tests ran" / SKIPPED, unittest's
  "Ran 0 tests" / `... skipped`; its menu says "No test ran last time"), read from the output (`--- PASS: TestX` / `go test -json`, `test a::b ... ok`, pytest's `PASSED path::test`
  summary and `-v` lines, unittest's and Django's `test_x (mod.Class.test_x) ... ok`; a parametrized test fails if any
  case fails). A test module, a class, or a test the output does not name shows how the run ended (its exit code). A
  program's ▶ shows no result. Results are this window's (they go when it closes).
- Debug starts the debugger (topic debug) with a configuration for just that: Go `mode: test` with `-test.run '^TestX$'`
  (or the package, for main), Rust a cargo build of the test target (`cargo test --no-run`) with the test's path and
  `--exact`, Python debugpy with pytest / unittest / manage.py test on that test, or the file.
- In a project on another machine the ▶ lines come from the editor's text; what a ▶ runs is worked out on that machine
  (host op `runnable_spec`: go.mod, Cargo.toml, the virtualenv there) and runs there, in its terminal; the debugger runs
  there too. An older Tern there: "The other machine runs an older Tern: update Tern there to run tests from the editor".

## Language servers (language helpers)

- Languages and the helper Tern uses (0.8.4; Settings → Languages & Tools lists them all): PHP → PHPantom (0.18.2;
  it knows Laravel and Blade itself: models, facades, routes, views, config keys), or Intelephense, plus Laravel LSP
  (`laravel/lsp`) next to it in a project with an `artisan` file (routes, views, config keys; also for Blade files);
  TypeScript / JavaScript (TSX, JSX, `.mjs .cjs .mts .cts`) → vtsls (an already installed typescript-language-server is
  used too); Vue → Vue language server 2.2 (`@vue/language-server@2.2.12`, in its own mode with the TypeScript library; a 3.x one is passed over: it needs TypeScript's plugin, "hybrid mode"); Svelte → Svelte language server; Python → (0.18.2) Pyrefly
  and ty together with the project's virtualenv (ty answers usages, implementations, rename and callers, Pyrefly the rest;
  one set-up, never two answers to the same question), or basedpyright (an installed Pyright is used too), plus (0.9.1) Ruff (`ruff server`) next to it in a project that configures Ruff
  (`[tool.ruff]` in pyproject.toml, ruff.toml, .ruff.toml), or in every Python project once you turn Ruff On in Settings →
  Languages & Tools (off there: never; a project without Ruff config shows it Off): Ruff's lint
  problems, its quick fixes ("Fix: …", "Disable for this line") in Show Context Actions with the other helper's, Organize
  Imports; the project's virtualenv's Ruff first (0.5 or newer), else Tern installs Ruff with pip into its own folder
  (offered first); Settings → Languages & Tools lists it as "Ruff — Python (lint, fixes,
  format)"; Go → gopls; Rust → rust-analyzer (the heaviest: 1.5–3 GB on a medium
  workspace); Java → Eclipse JDT LS (needs JDK 21 or newer: the project's JDK of Settings → Runtimes, else the JDK path
  of Settings → Runtimes, else one found here); Kotlin → Kotlin LSP (0.9.1: set up by Tern, see below; it
  brings its own Java, and the project's JDK of Settings → Runtimes is given to it as JAVA_HOME for importing Gradle /
  Maven projects; it sends its errors only when asked, which Tern does since 0.18.2); C / C++ / Objective-C → clangd;
  CSS / SCSS / Less, HTML, JSON → the servers of vscode-langservers-extracted; YAML →
  yaml-language-server; Bash / shell → bash-language-server.
- (0.18.2) **What you have stays.** PHP and Python have two helpers to choose from. The first in the list is suggested to
  who has none; who already has one (Tern set it up, or it is your own on PATH or in the project) keeps using it until they
  choose the other. A choice is kept on the project's machine, for every project there, and deletes nothing.
- (0.18.2) A Django project gets Django's types for Pyrefly with the same question (0.6 MB), unless its virtualenv has
  `django-stubs` itself. basedpyright checks at the level "standard", unless the project's own config says another.
- (0.18.2) Go: gopls needs Go 1.27 or newer to be built. A machine without it is asked for Go itself too (68 MB, from go.dev):
  it goes into `~/.tern/servers` and is used by Tern's helpers, Run tasks and debugger. New terminals and Claude's sessions have it
  too when there is no other Go there; a Go of your own always comes first. gopls
  reads files behind build tags when the project has its tags set (Settings → Languages & Tools, "Go: build tags"), and draws its hints only
  when "Go: inlay hints" is on (off by default). Reading a big Go project the
  first time takes some seconds and up to 3.9 GB for a short time; after that it is kept on disk.
- (0.18.2) golangci-lint after a save: when the Go project has its config (`.golangci.yml`, `.yaml`, `.toml` or `.json`) and
  golangci-lint is there (yours, or Tern's: 15 MB, version 2), a saved Go file's package is checked and what it
  finds stands with the other problems, named golangci-lint. One check at a time; a newer save of the package ends its older check, other packages wait for their turn. What
  you type meanwhile moves its marks; the lines you changed are checked at the next save. Without the
  config nothing runs. "Turn off here" / "Turn off everywhere" is at its row in Settings → Languages & Tools.
- (0.18.2) Python: usages and "Rename" ask both helpers (ty and Pyrefly) and put what they find together, so a Django model's
  field is found in views, forms and tests. PHP: a WordPress theme or plugin opened by itself, inside a WordPress, knows
  WordPress's functions and classes. The free Intelephense cannot rename or go to implementations ("Intelephense cannot rename this").
- (0.18.2) What a helper says is shown: an error or a warning in a card in the corner (20 seconds, or until closed), a question
  with its answers as buttons (it waits for yours), a plain message shortly at the bottom. The newest 20 are in the helpers' menu under "Messages".
- Optional: files open and edit without one. (0.18.2) The helpers of a project's languages start when the project opens, so the first question finds them ready (what is not set up is not started). There is one per language and folder of its own: the nearest composer.json, pyproject.toml, go.mod, package.json, Cargo.toml… above a file decides (a workspace's lock file goes first), so `api/` in PHP with its own `vendor/` and `web/` in TypeScript each get their own packages and virtualenv. It is looked for and started in the background (typing, hover and completion never wait for it); a completion, hover or ⌘-click asked while it starts is answered when it runs. Servers stop when the project closes, and those of a project not used for 10 minutes are stopped. A stopped server starts again by itself at the next completion, hover, ⌘-click or command in any open tab, and every open file of its language is opened in it again (errors come back). (0.18.2) While a helper still reads the project, go to, usages and implementations say "Reading project… 38 %" instead of showing equal names. A server that ends by itself (a crash) starts again the same way; one that ends by itself 3 times within 3 minutes is left alone for 2 minutes and the status bar says "<server> stopped by itself 3 times in a few minutes".
- The server always works on what you see: a tab's text is sent while you type, a closed tab is closed in the server (it reads the file from disk again), and files changed on disk by anyone (Claude, git, a terminal, the file tree) are told to it twice a second (`workspace/didChangeWatchedFiles`: made, changed, removed), so a class Claude just made or `git pull` brought is found. When changes were too many to keep (a huge checkout) or the watcher had to start again, the server is told every file of its language changed since its last look, and the ones removed. Several servers and the other machine's file tree share one watcher per folder: one ending never stops another's changes. Only the files of its language and their project files count (PHP: `.php`, composer.json / composer.lock; TypeScript: `.ts .tsx .js .jsx .mjs .cjs .vue`, package.json, tsconfig.json; Python: `.py .pyi`, pyproject.toml, its lock files…; Rust: `.rs`, Cargo.toml / Cargo.lock; Go: `.go`, go.mod; Java: `.java`, pom.xml, build.gradle…; C / C++: sources, headers, compile_commands.json). An open file that changed on disk reloads (no unsaved edits) and the server gets its new text. (0.18.2) New, renamed and removed folders, `composer install`, a changed lock file and a switched branch reach it too.
- Paths with any characters work: scoped packages (`node_modules/@types/…`), folders like `app/[id]/`, spaces and accents (`~/Développement`): definitions open the right file and their errors show.
- Where Tern looks: Tern's own folder `~/.tern/servers` first (what it set up), then the project's own copy
  (`node_modules/.bin`, `vendor/bin`), then for Rust the rust-analyzer of your toolchain (the project's in `rust-toolchain.toml`, else rustup's default; (0.18.2) only looked for on the disk), for C / C++ Xcode's clangd, then the
  login shell's PATH (read once: servers installed with nvm, Homebrew or asdf are found even when Tern was started
  from the Dock). TypeScript uses the project's own `typescript` package if present.
- (0.9.1) A helper found outside Tern's folder (the project's copy, PATH, Xcode's clangd) is used only when its version
  fits: Intelephense 1.10, vtsls 0.2, typescript-language-server 4, Vue language server 2.x (not 3), gopls 0.12, clangd
  15, bash-language-server 5 or newer (its `--version`, read where the project is, in the background, remembered until
  the program changes; one whose version cannot be read is used). Too old: Tern sets up its own and uses it, and the
  helpers' menu (under "This file") and Settings → Languages & Tools say why: "Tern uses its own Intelephense: the
  Intelephense at /usr/local/bin/intelephense is 1.8, older than 1.10".
- The project's runtimes (Settings → Runtimes, topic run) are used by its helpers: the chosen Node comes first on PATH
  for the npm-based ones (Intelephense, vtsls, Vue, Svelte, CSS / HTML / JSON, YAML, Bash), the chosen JDK runs JDT LS,
  the chosen Python virtualenv is the environment of Python's helpers (else the project's `.venv`, `venv`, `env` or Poetry's).
  A helper already running keeps what it started with; (0.9.1) when the project's choice changes (Settings → Runtimes,
  or Claude's tern_runtimes), a bar above the editor asks "Restart <helper> to use <runtime>?" (for example "Restart
  Eclipse JDT LS to use JDK 21?", "Restart vtsls to use Node 22?") with "Restart" (stopped and started again for the
  open files of its language, with the new runtime) and "Later" (not asked again for that choice). Which runtime each
  helper depends on: JDT LS and Kotlin LSP the JDK, the npm-based ones Node, Python's the virtualenv, Laravel
  LSP PHP, gopls Go, rust-analyzer Rust. A change made in this window is seen at once; one made elsewhere (Claude on the
  project's machine) within 20 seconds while a helper runs. In a project on another machine the choice and the
  runtime's version are read there.
- **General helpers** (0.18.2: CSS, HTML, JSON, YAML, Shell, Prettier) come by themselves, once per machine, in the background; there is no question. They need Node (see Settings → Languages & Tools).
- **A language's helper is offered** (0.18.2). The packages a project itself names (Rust crates, `@types`) are fetched by its helper as in any editor. When the helper of PHP, Python, Go, JavaScript / TypeScript, Vue, Svelte, Rust, Java, Kotlin or C / C++ is missing, a bar above
  the editor asks once per language: "This project uses PHP. Install PHP support?", with what comes, how big it is, from whom and its
  licence ("PHPantom 1.1.0 · 19 MB, 61 MB on disk · GitHub: PHPantom-dev · MIT"; "On <machine>" for a project elsewhere).
  "Install" installs that; "Choose…" shows everything there is for the language (the other engine, the debugger, the formatter) to tick;
  "Not now" is for this project (another project asks once); "Don't ask again" is for the language on that machine. After either the
  status bar says "PHP: not installed": a tap on it asks again, "Install" next to it (not while the bar asks) installs what is suggested. The yes
  is that machine's and counts for every project on it; a new version of a helper is offered again.
- (0.18.2) A tool you need just now (Pint for Reformat Code, the Java debugger) is offered in a
  card: "Laravel Pint is not installed. Install it?" (one question at a time: the bar waits behind it); after Install what you asked for goes on by itself. A database type that needs a
  client (DuckDB, Oracle) has "Install" next to the error. A save that formats asks once ("Not now" is kept). On a machine with an older Tern,
  which would install by itself, the same question comes first and says "Its Tern is older: update Tern on <machine>".
- How a helper is set up: it is installed where the project is, into `~/.tern/servers` (never system-wide, never with sudo): npm packages
  (`npm install --prefix ~/.tern/servers …`), basedpyright with pip into its own virtualenv there, gopls with
  `go install` (its program into Tern's folder), PHPantom, Pyrefly, ty, Django's types and Go as release downloads checked
  against their SHA-256 (each in its own folder: a helper you had is never written over), Laravel LSP with `composer global require` (Composer's home in
  Tern's folder), rust-analyzer with `rustup component add` (else a download), clangd, Eclipse JDT LS and (0.9.1)
  Kotlin LSP (its standalone archive of release 271.3588.0, for macOS and Linux, Apple silicon and Intel; it
  runs `bin/intellij-server --stdio`) as release downloads checked against their SHA-256 (checked and unpacked from the
  file, never read into memory whole; a zip's links are kept as links, never one leading out of its folder) (a file that does not match is deleted, never run), unpacked beside Tern's
  folder and put in place only once complete (clangd is found where its release unpacks, `c/clangd_<version>/bin/clangd`;
  a cancelled or broken set-up leaves the old one as it was, and a folder without its completion mark counts as not
  installed, so Install repairs it). One set-up at a time per folder: the npm-based helpers (PHP, TypeScript, Vue,
  Svelte, CSS, HTML, JSON, YAML, Bash) share one, so a second waits ("Waiting for another helper's set-up to finish
  before …"). Closing one project stops a set-up only when no other project (or member of a remote one) waits for
  it. (0.18.2) Without a network a set-up ends at once and says so ("PHPantom could not be downloaded: no connection to github.com. Check the
  network, then try again"), and "Cancel" also takes the yes back: you are asked again the next time. (0.9.1) "Cancel" stops a set-up now, for every project and device waiting for it: beside the status bar's
  step, in the helpers' menu (under "This file", in place of Install) and in Settings → Languages
  & Tools. The
  language shows "not installed" with Install again, nothing it set up so far counts as installed (a download is
  put in place only once complete; npm, pip, Composer or curl is stopped), and it is not set up again by itself in
  this session (Install, Set up or Try again does). The status bar shows
  a spinner and the step ("Installing Intelephense with npm…", "Downloading clangd…",
  "Checking…", "Unpacking…"); when it is ready the open files of that language get it. What it
  needs is checked first, with a plain message: "Node 18 or newer is needed for Intelephense (this machine has 16.20)
  — Install Node (https://nodejs.org)" (also Python 3.8 for basedpyright, Go 1.27 for gopls unless Tern's own is set up, PHP 8.2 and Composer for
  Laravel LSP, JDK 21 for JDT LS); the menu's "Get it" opens that page. A failed set-up is tried again at once with
  "Try again" in the menu or Install in Settings, and by itself at the next file of that language a minute later at
  the earliest (never in a loop).
- Status bar: the file's helper with a dot: green running, amber "· starting" or a spinner "· installing…", red
  "· error", grey "· off" or "PHP: not installed" with "Install". A tap opens the helpers' menu ("Language helpers"): the file's helper
  and its state (with Install / Try again / Turn on / Get it), then every helper running for the project with its
  memory ("612 MB", read with `ps` where it runs, every 2 seconds while the menu is open; "· on the other machine") and
  "Stop" (it starts again when you work on a file of its language), and "Settings…". Helpers still stop by themselves
  after 10 minutes in another project, and (0.15.0) at once when their project is closed (they kept running until
  Tern quit).
- Python: the project's virtualenv is found where it usually is (`.venv` of uv / Poetry in-project / `python -m
  venv`, `venv`, `env`, then Poetry's own folder for the project) and its interpreter is given to Python's helpers, so
  imports of its packages resolve; only open files are checked for problems (memory). Usages cover the whole project, also
  when its own config limits what ty checks.
- In a project on another machine the helper is looked for, set up and run on that machine (its login PATH, its
  runtimes, its `~/.tern/servers`); Settings → Languages & Tools lists that machine's helpers and Install installs there. What you chose for PHP and Python is that machine's. An older Tern there starts one helper per language
  at the project's top, and knows only PHP's, TypeScript's, Python's and Rust's: "The
  other machine runs an older Tern: update Tern there for <helper>".

## Language-server features

- (0.18.2) Suggestions: Tern's own list opens while typing (after letters, digits and what the language asks for, such as `.`, `->`, `::`; Settings → Languages & Tools "Suggestions while typing" turns that off); "Basic Completion" (⌃Space) asks for it. ↑ / ↓ and Page Up / Down move, Enter or Tab takes the chosen one, a tap takes one, Esc closes. Each row has the kind, the name with the letters typed in bold, what it takes and where it comes from; what the helper writes about the chosen one shows beside the list when you stop typing or moving for a moment (0.2 s). Enter before that is fine: the name goes in at once, its brackets and import right after. The helper's own order counts, then how well the letters fit. Each key narrows the list at once; the helper is asked again only for a new word or when it said its list is not complete. Where two helpers answer, the first one's names show at once and the other's join.
- (0.18.2) Taking a suggestion replaces the word as it stands now (never `os.pathpa`), adds the import it needs, and a function comes with its brackets, whichever helper answers: the cursor is between them with parameter help open when it takes something, after them when it takes nothing; where the helper gives the arguments too, Tab goes from one to the next (while the list is closed). One ⌘Z takes all of it back. With several cursors it goes in at each of them. A function that has its brackets already gets no second pair, and one that is only named (in an import, as a tag, after `typeof`, in `{ a, b }`) gets none; in TypeScript and JavaScript a constant that is a function (`const add = (a, b) => …`) is a function too. An import its helper sends later goes in by itself, unless the suggestion was taken back meanwhile.
- (0.18.2) Names are coloured by what the helper knows they are (types, functions, properties, constants; an outdated one struck through), over Tern's own colours, which show at once. The name at the cursor is marked everywhere in the file after a short rest.
- Hover shows type / documentation ("Reading project…" while the helper still reads it); diagnostics underline errors and warnings. (0.18.2) They move with their text while you type, until the helper's new answer. What a helper changes in a file (a rename, a quick fix, imports, formatting) is one ⌘Z.
- (0.18.2) "Go to Declaration" in Python goes to the code itself, not to a file that only names types (`.pyi`), when the code is in the
  project's environment (a Django field); without the code (Python's own built-in functions) the types open.
- (0.18.2) Going to a name waits for its answer: ⌘-click, "Go to Declaration", type, implementation, usages and Peek show a small card at the name when it takes longer than a moment ("Reading project… 38 %") with "Cancel"; Esc, another key or a click elsewhere calls it off too. Places found only because they have the same name are said to be that ("Same name, not checked"). What a file's helper cannot do is not offered: grey in the menu bar, left out of Find Action and the right-click menu.
- (0.18.2) Right-click in the code: "Go to Definition", "Peek Definition", "Go to Type", "Go to Implementation", "Find Usages", "Rename…", "Quick Fix…", with cut, copy and paste.
- "Go to Declaration" (⌘B, or ⌘-click): jumps to the definition, at its line and column. Several definitions (an overloaded or twice-defined name) are listed in Search Everywhere's Text tab, each with its line's text, to pick one; none: "No declaration found for “word”" (⌘B). Without a language server's answer (none for the file, or it found nothing; while it still starts or reads the project Tern waits for it or says "Reading project…", 0.18.2) Tern first resolves the exact target where the project is (0.8.4): a PHP class through Composer's rules (composer.json `autoload` / `autoload-dev` PSR-4, and after `composer install` vendor/composer/autoload_psr4.php and autoload_classmap.php), through the file's `use` lines (aliases, `use A\{B, C}` groups) and its namespace; a JS / TS / Vue import (the module string or a name it imports) to its file: relative paths (extensions, `index` files, `./a.js` that is `a.ts`), tsconfig / jsconfig `paths` and `baseUrl` (through `extends`), packages in node_modules (`types` first, `exports`, `module`, `main`) and `@types`; a Python import (`from a.b import c`, `import a.b as x`, relative `from . import y`) to its module in the project, its `src` or its virtualenv's site-packages; (0.9.1) a Go import path (on the string of an import line) to its package's file (the one named after the package, else doc.go, else its first Go file): the module of go.mod, the other modules of a go.work, a local `replace`, vendor/, the module cache at the version go.mod requires (`$GOMODCACHE`, else `$GOPATH/pkg/mod`, else `~/go/pkg/mod`), Go's own library (`fmt`, `net/http`) of the project's Go; `pkg.Name` to the file of that package that defines Name, `pkg` itself to the package; a Rust `mod foo;` to foo.rs or foo/mod.rs (from a.rs: a/foo.rs; a `#[path = "…"]` above it), and a path (`use crate::a::b::Item`, `self::`, `super::`, a `use a::{b, c}` group, a crate of the workspace or a path dependency by its name, a dependency in Cargo's registry at Cargo.lock's version) to the module clicked, or to the item's line in its module's file. Else its own symbol reader: every class, interface, function… of that name in the project, found in the background (the window never waits; these are Search Everywhere's symbols, read once and kept up to date by the file watcher, freed when the project closes or after 15 minutes unused); a place found that way by ⌘B is said: "Found by its name only" (0.18.2).
- "Go to Type Declaration" (⌃⇧B): the declaration of the type of the symbol at the cursor (the server's `typeDefinition`); several are listed; none: "No type declaration found here".
- (0.9.1) "Call Hierarchy" (⌃⌥H; ⇧⌥H in the VS Code preset; Go → Call Hierarchy; Find Action): with the cursor on a
  function or method, a popup "Call Hierarchy — <name>" shows who calls it ("Incoming Calls", the default) or, with the toggle in its header, what it calls ("Outgoing Calls"). The first level is open; the
  triangle (▸ / ▾) beside a row opens or closes its own callers or callees (a tap, any depth; "…" while asked); each
  row shows the kind letter, the name, the server's detail, "· N calls" when it calls more than once, and file:line.
  A tap (or ↑ ↓ and Enter) goes there: a caller at its call, a callee or the function itself at its definition (Back
  returns). Answered by the file's language helper where the project is (its `callHierarchy` requests; on another
  machine its helper there); none for the file: "No language helper for this file: no call hierarchy here"; a helper
  without it: "<helper> has no call hierarchy"; not on a function: "No function here: put the cursor on a function or
  method name".
- (0.18.2) "Type Hierarchy" (⌃⌥⇧H; ⌃H in JetBrains Classic; Go menu; Find Action): with the cursor on a class, interface or type, what
  is made of it ("Subtypes") or what it is made of ("Supertypes"), as the same tree as Call Hierarchy. Offered where the helper
  has it (gopls, Pyrefly, PHPantom, JDT LS, clangd…).
- (0.18.2) "Go to Super" (⌘U in the JetBrains presets and Tern classic, ⌃⌘U elsewhere; Go menu; Find Action): from a method to the one it overrides
  or implements, up through the classes and interfaces above (several: a list); on a class, to what it extends. "Nothing above
  this" when there is none.
- (0.18.2) "Show Usages" (⌥⌘F7 or ⌃⌥⇧U): the same list as Find Usages, for those who know that key.
- (0.18.2) "Next Method" / "Previous Method" (⌃⇧↓ / ⌃⇧↑; Sublime Text ⌃⌥↓ / ⌃⌥↑; Go menu): the cursor to the next or previous
  function or method. No language helper needed.

## Commands that write code (0.18.2)

All are in the Code menu, in Find Action and have a key in every preset (Settings → Shortcuts); the main ones are also in the
editor's right-click menu.

- "Generate…" (⌃⏎; also ⌃N in JetBrains Classic; in the file tree: a new file), "Implement Methods…" (⌃I; ⌘I in JetBrains Classic),
  "Override Methods…" (⌃⇧O; ⌘O in JetBrains Classic): a list at the cursor with only the language helper's actions of that kind
  (constructor, getters, missing methods…); Enter or a tap applies one. "Extract Method…" (⌥⌘M), "Extract Variable…" (⌥⌘V) and
  "Inline…" (⌃⌘I; ⌥⌘N in JetBrains Classic) work the same way on the selection. What is offered depends on the helper; none:
  "Nothing to generate here", "Select the code to extract first" and the like.
- "Move…" (⌃⌘M; also F6 outside the VS Code and Zed presets): the helper's move actions for the name at the cursor; it has none: "Move to…" for the file.
- "Safe Delete" (⌃⌘⌫; also ⌘⌦ in JetBrains Classic): with the cursor on the name of a function, method, class or variable where it is declared, Tern looks
  for its usages. None: the declaration goes with its comment (one ⌘Z brings it back). Any: nothing is deleted, the places are
  listed ("“total” is used in 2 places") with "Delete Anyway". Its use inside itself does not count. Without a language
  helper's answer the same word in the project's files counts ("The text “used” is in 1 other place"). In the file tree it
  moves the files to the Trash, as ⌘⌫ there.
- "Copy Reference" (⌥⇧⌘C): the full name at the cursor (`\App\Models\Shop::one`, `package.Class.method`), else the path and
  line (`src/Shop.php:12`).
- "Complete Statement" (⇧⌘⏎ in the JetBrains presets and Tern classic, ⌃⇧⏎ elsewhere): closes the open brackets and quotes of the line, adds the `;` or the
  block the language needs, and puts the cursor where one types on. "Start New Line" (⌘⏎; ⇧⏎ in JetBrains Classic) and
  "Start New Line Above" (⌥⌘⏎ in the JetBrains presets and Tern classic, ⇧⌘⏎ elsewhere) open an empty line without breaking the one the cursor is in.
  No helper needed.
- "Structure Panel" (⌘7; View menu): the open file's classes, methods and fields under the file tree, all the time (File Structure is the
  same as a popup). It follows the cursor; a tap goes there; ✕ closes it; its height changes by dragging its upper edge and is kept.

## Hints, usages and quick fixes

- (0.9.1) Inlay hints (Settings → Languages & Tools "Inlay hints", On by default, also for people updating from an
  older Tern): the language helper's parameter names and
  types drawn in the code in a muted colour (not part of the file; the cursor steps over them, copying leaves them out):
  for example `greet(name: "Ann")`, `let x: number`. Asked after each edit (100 ms after typing stops) for the whole
  file, or for a file of more than 3000 lines the rows shown and 300 around them (asked again when you scroll past
  them); moved with the text while you type. vtsls and typescript-language-server are asked for the parameter names of
  literal arguments and enum values, gopls (only with "Go: inlay hints" on) for parameter names and composite literal fields; Pyrefly, basedpyright, rust-analyzer,
  clangd, jdtls and Kotlin LSP show their own defaults; a helper without hints shows none. Off: they go at once.
- "Go to Implementation" (⌘⌥B): one result opens; several are listed in Search Everywhere's Text tab; none: "No implementation of “word” found".
- "Find Usages" (⌥F7): all references including the declaration, listed in Search Everywhere's Text tab (a fixed list with each line's text, from the editor for open files; Enter opens one at its line); none: "No usages found for “word”". Without a language server's answer (0.8.4) it lists the name's text matches instead: every whole-word, same-case occurrence in the project's files (Find in Files' search, where the project is, up to 1000), with the note "Text matches for “word” (no language helper answered): every whole-word “word” in the project" above the list.
- "Show Context Actions (Quick Fix)" (⌥⏎; ⌘. in VS Code and Zed; also ⌘. / ⌃. in the editor and Find Action): the language server's quick fixes and refactorings for the cursor or selection (with the problems on those lines), in the editor's own menu at the cursor; ↑ ↓ and Enter (or a tap) applies one (Enter only chooses: it never types a new line as well, here and in the completion list): its edits go into the editors of open files (one ⌘Z each, unsaved edits kept) and into files not open where the project is; an action with a command runs it in the helper (edits it asks for are applied the same way, and it is told whether they were). (0.18.2) One that changes nothing says so, with the helper's reason; after TypeScript's Extract the "Rename" box opens for the new name (Esc keeps it). (0.18.2) A quick fix that changes several files changes all of them or none, also files it makes, renames or deletes, with one "Undo" in the message ("Changed (3 places)"). None: "No quick fixes here". Without a running server: "The language helper is not running for this file (see the status bar)".
- "Problems" (⌘6; ⌘⇧M in VS Code and Zed; also the status bar's count ✕ errors ⚠ warnings): a popup listing every problem the project's language servers reported, grouped by file (errors first in each, with line:column and the server's name), "Problems — N errors, M warnings"; a tap or Enter opens the place. Most servers report the files you open. None: "No problems…". A stopped server's problems leave the list with it.
- "Rename (symbol, or a file in the tree)" (⇧F6): a "Rename" box filled with the name under the cursor, taken from the editor (unsaved edits included), for the new name ("Enter renames it everywhere · Esc to close"; the "Rename" button does the same). The server computes the edits on what the editors show; files open in a tab are changed in their editor (unsaved edits kept, saved like any edit: auto-save or ⌘S, ⌘Z undoes), files not open are changed on disk where the project is; toast "Renamed (N places)", with "(N places, M files)" and "Undo" when files not open changed too. (0.18.2) While a helper starts or still reads the project, the rename waits for it (all the while it says "Rename waits: Reading project… 38 %", with "Cancel"; Esc cancels it too; at most a minute, then it says so and changes nothing), so it finds every place, in the project it was asked in, whatever you open meanwhile. All files change or none (a file that cannot be written stops it, and says which); the one Undo puts every file back. With the file tree focused, ⇧F6 renames the selected file instead (topic files).
- (0.9.1) "Organize Imports" (⌃⌥O in Tern classic and JetBrains; ⇧⌥O in VS
  Code and Zed; Code menu): the language helper's `source.organizeImports` actions for the whole file (unused imports
  removed, the rest sorted; (0.18.2) all of them, when it has one for each), applied in the editor (one ⌘Z). In Python Ruff does it
  (when it is on for the project). Already so, or a helper that cannot: "No imports to organize"; none: "No language helper for this
  file (see Settings ⌘,)". A remote project's helper runs on that machine.
- (0.9.1) "Peek Definition" (⌥Space or ⌘Y in Tern classic and JetBrains; ⌥F12 or ⌃⌥P
  in VS Code; Go menu): the definition of the symbol at the cursor in a small popup ("<file>:<line>" with its lines,
  the definition's line marked) without leaving the file. Enter or "Open ⏎" opens it there (Back comes back); Esc, ✕
  or a click outside closes it. The language server answers (the first definition); without one, Tern's own symbol
  reader. A file of another machine is read there. None: "No definition found for “word”".
- (0.18.2) Parameter help: after `(` what the call takes shows by itself above the line, the argument the cursor is at marked; it follows the cursor through the arguments and closes at `)`, with Esc, or when the cursor leaves the call. Several forms of a function: "1 of 3" with arrows. "Parameter Info" (⌘P) shows it at any time; none: "No call here", or that the helper still reads the project. Settings → Languages & Tools "Parameter help" turns only the opening by itself off.
- Without a server for the file, Rename and Parameter Info say "No language helper for this file (see Settings ⌘,)", Go to Implementation "No language helper for this file (see Settings → Languages & Tools)"; while it is still starting they say "The language helper is starting… try again in a moment" (Find Usages lists text matches, see above).
- A server's edits (rename, reformat) that insert several texts at one place keep the server's order.

## Claude and the editor

- "Send Selection to Claude" (⌘⌥K): puts `@relative/path#Lx-y` plus the selected code (if under 60 lines) into the Claude message box; with no selection `@relative/path `. The user sends it.
- Selecting text with the mouse shows an "Ask Claude" button that does the same.
- Claude sees the open file, cursor and selection with tern_view, and opens a file at a line with tern_open. With tern_action it can run navigation commands in the editor (e.g. GotoLine, Find, GotoDeclaration, FindUsages, GotoNextError, CollapseRegion, Back, NextTab, SaveAll; since 0.9.1 also ReopenClosedTab, RecentLocations, SplitVertically, SplitHorizontally, MoveEditorToOppositeTabGroup, Unsplit, HideAllWindows, GotoTest, ShowBookmarks) but no command that changes the text; Claude edits files with its own file tools, and the editor reloads them.

## Previews

Markdown files have a preview and HTML files open as pages (below). Mermaid diagrams and HTML that Claude writes in the chat are rendered in the chat (topic claude); web pages open in the Web panel (topic web).

## Markdown: Code, Split, Preview (0.18.0)

- An open .md, .mdx or .markdown file has "Code", "Split" and "Preview" at the end of the breadcrumbs row. Code is the default; the last one chosen is how the next Markdown file opens.
- Front matter (the `---` block at the top of a file) shows as a small list of its names and values, or as code when it is nested.
- The preview follows the text as it is typed, with tables, code ("Copy"), Mermaid diagrams and front matter. Pictures show relative to the file (`/x.png`: from the project's folder), also on another machine (each up to 8 MB; not for a viewer of a Tern Server).
- Links open by the rule of topic chat, "Links and paths"; `#heading` scrolls to that heading (in a file without diagrams).
- (0.18.2) ⌘F searches the preview itself: every match is marked in the drawn text (tables, code and folded parts too; a diagram or the front matter gets a line around it), Enter / ⇧Enter or ↑ ↓ go to the next / previous, "3 of 12", Escape or × closes. It finds what is shown, not the Markdown signs. In Split it searches the side you are in. Replace in File shows Split, since it needs the text.
- A search hit or a `file.md:12` while only the preview shows brings the code back for that file.

## Links in files (0.18.0)

- Hold ⌘ over a web address, or a path of a file that is there: it is underlined, and a file's full path shows by the pointer; ⌘-click opens it. ⌘-click on code still goes to the declaration.
- Without a keyboard: right-click it: "Open Link", or for an address "Open in Tern" and "Open in Browser".
- With "⌘-click adds a cursor" on (topic settings), use the right-click menu.

## HTML files (0.18.0)

- "Open in Tern" (the Web panel) and "Open in Browser" (the device's default browser) are at the end of the breadcrumbs row, and in the right-click menus of its row and its tab. For a project on another machine both open it in Tern (the page is on that machine; a message says so). Where you may only watch (a viewer of a Tern Server) neither is offered. Styles, scripts and pictures beside it load; in Tern the page reloads when a file is saved.
- The machine with the file serves it on its own localhost address under a random name while Tern runs, only that project's files (or, for a file outside the project, its folder), never hidden ones such as .env.
- On another machine: "Open in Tern" only (the browser here cannot reach that machine's page).

## Remote projects

Files of a project on another Mac open and save over the connection (large ones too: of a very large one only the part in view comes over it); changes made there (by Claude or others) are fetched again like local ones. Formatter and language server run on that machine: Reformat Code formats there; the server there hears about files changed on that machine's disk from that machine itself (also with no device connected); a rename changes files that are not open on that machine; ⌘B / ⌘-click without a server (Composer's rules, imports, symbols), Find Usages' text matches and the lines of Find Usages are found there; File Structure and the breadcrumbs' symbols are read there (your unsaved text is sent with the question); a language helper is set up there (its steps shown here) and its memory is read there; Reformat Code asks there whether the project has a formatter before the helper formats. A jump into a file that is not open yet (definition, usage, search hit, symbol, Back) opens it at its line when it arrives. (0.9.1) Go to Test lists the project's files on that machine; Peek Definition, Recent Locations and Show Bookmarks read the lines of files not open there; Organize Imports runs in that machine's language server; Reopen Closed Tab asks that machine for the file again. (0.9.1) What a ▶ of the gutter runs is worked out there and runs in a terminal of that machine (its debugger debugs it there); ⌘-click on a Go import or a Rust `mod` / `use` path resolves there; Ruff runs there. Starting there: "The language server is starting on the other machine…". (0.9.1) While you type, only what changed
goes to the language server (the range of the edit, for every server that takes ranges, on this Mac too; a server that
takes only whole texts still gets the whole text): a letter typed in a 5,000-line file of another machine sends a
letter, not the file. File Structure and the breadcrumbs of a file with unsaved edits get its text there once, then
only the edits (the whole text again when that machine does not have it, or runs an older Tern). Call Hierarchy and
inlay hints come from the helper there. (0.9.1) The helper's copy of a file never stays wrong: when a send to the
other machine is lost (the connection dropped), every open file is opened again there with its whole text at the next
edit, and the whole text goes again after 200 edits or 2 minutes anyway. Edits a helper makes (Reformat Code, format
on save, rename, quick fixes, Organize Imports) are applied only to the text they were made for: typed meanwhile, they
are dropped with "The file changed while the language helper worked: nothing was changed, try again" (this Mac too).
