# The editor

The editor shows the project's open files as tabs with a code editor (syntax highlighting, find / replace, multiple cursors, folding) plus Tern's line commands (comment, duplicate, delete, move, join, extend selection), saving and auto-save, reformatting with the project's formatter, and language-server features (completion, hover, go to declaration / implementation, find usages, rename, parameter info, error underlines, quick fixes, Problems) for every language with a language helper (PHP, TypeScript / JavaScript, Vue, Python, Go, Rust, Java, C / C++, CSS, HTML, JSON, YAML, shell…), plus File Structure and breadcrumbs without one. Shortcut keys below are Tern classic's (the keys of a user from before 0.8.2); a new install has the VS Code preset, and JetBrains, Sublime Text and Zed presets exist (settings topic, Shortcuts: e.g. VS Code F12 Go to Declaration, ⇧F12 Find Usages, F2 Rename, ⌃G Go to Line, ⌘D Select Next Occurrence, ⌥↑/⌥↓ Move Line). The user can change every key in Settings → Shortcuts, and tern_help topic "shortcuts" has the current ones. The menu bar has them all too: Edit → Find (Find…, Replace…, Find in Files…, Replace in Files…, Select Next Occurrence), Go (Find Action…, Search Everywhere…, Go to File… / Class… / Symbol… / Line…, File Structure…, Recent Files…, Back, Forward, Go to Definition, Go to Implementation, Go to Type Declaration, Find Usages, Next / Previous Problem, Previous / Next Tab, Switch Project…) and Code (Quick Fix…, Rename…, Reformat Code, Comment Line, Duplicate Line, Delete Line, Move Line Up / Down, Join Lines, Add Cursor Above / Below, Extend / Shrink Selection, Basic Completion, Parameter Info, Quick Documentation, Fold, Unfold), each with the key of the preset in use.

## Opening files

- Click a file in the tree, pick it in Search Everywhere / "Go to File" (topic search), or Claude opens it with tern_open (`{"path": …, "line": N}`).
- Opening a file switches the center back to the Editor (from Review, Databases, Docker or Web), brings the files back if Claude was taking the middle, focuses the editor and adds a tab.
- Limits: a text file larger than 5 MB is not opened ("File is larger than 5 MB"); a text file that is not UTF-8 is not opened ("Binary or non-UTF-8 file").
- Files that are not text never open in the editor. Tern knows a file's kind by its name (about 450 extensions and names), else by its first 8 KB (a zero byte or bytes that are not UTF-8: not text). A picture Tern can draw (PNG, JPG, GIF, WebP, BMP, ICO, TIFF) opens in its tab as an image view (fitted to the tab) with its kind, size and the buttons below. Every other file that is not text (audio, video, archives, fonts, PDF and Office documents, programs, databases…) opens in its tab on a card: its badge, name, kind and size, a line on what to do, and "Quick Look" (macOS Quick Look plays media, lists archives, shows documents), "Open with Default App" ("No app on this Mac opens this kind of file" when none does), "Reveal in Finder", and "Open as Text Anyway" when its content is text after all (e.g. a .dat of numbers). SVG opens as text (as in VS Code). A name that says text but content that is not (a Keynote .key, a pickle, a program called build) or a text file over 5 MB opens on the card too (it says why: "Not UTF-8 text" or "Larger than 5 MB: too large for the editor"), never only an error, also after a restart. A picture Tern cannot draw (damaged, or a format it does not read such as AVIF) says "Tern cannot draw this picture (damaged, or a format it does not read): Quick Look or its app can." with the same buttons; pictures over 30 MB open on the card. Pictures and cards follow the disk (changed: drawn again; deleted: the tab is struck through) and keep their tab after a restart or a rename. Quick Look opens one window: Space again (or Quick Look of the same file) closes it. With a picture or card in front the editor's keys do nothing and ⌘S saves nothing. A file of another machine that is surely not text by its name (audio, video, archive, font, document, program, picture) shows the card with "Download to this Mac" (copied to Downloads) and "Open as Text Anyway"; other names are asked for as text as before. There is no hex view. Claude: tern_open of such a file shows its card or picture and answers "Shown <file> (Audio, 4.1 MB): it is not text…"; tern_view says "File in front: <file> (kind, size, shown on a card, not text…)"; to play, unpack or convert one, Claude uses its shell (open, qlmanage, ffprobe, unzip…).
- After a restart the tabs come back; each file is read when its tab is first shown (a file that is not text comes back as its picture or card).
- With no file open: "No file open" / "Press ⇧ ⇧ to search, or pick a file in the tree".

## Tabs

- Each tab: file badge, name, a clay dot when Claude changed the file, an amber dot when it has unsaved edits (shown only when it has no clay dot), and × to close.
- Closing a tab with unsaved edits saves them first; there is no "discard changes?" question.
- ⌥-click on a tab's × closes all other tabs.
- Drag a tab onto another to reorder.
- "Close Tab" (⌘W) closes the active tab. "Previous Tab" (⌘⇧[) and "Next Tab" (⌘⇧]) switch tabs, wrapping around at the ends.
- Above the code: breadcrumbs with the file's path relative to the project, then (0.8.4) the symbols that hold the
  cursor (for example `Cart › total`, each with a kind letter: C class, I interface, f function, m method, K constant,
  p property, # heading). A tap on one goes to its line (Back comes back). They come from Tern's own structure
  reader (see File Structure), so they work without a language server and on remote projects.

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
- Quick Documentation (⌃J, or Find Action): what the language server says about the symbol at the cursor (what a
  mouse hover shows), in a popup a tap closes.

## Saving and auto-save

- "Save" (⌘S; ⌘S always saves, even if the user rebinds the action) saves the active file only (despite its id SaveAll), shows "Saved", tells the language server and refreshes git. If "Reformat on save" is on (Settings → Editor) an explicit ⌘S also reformats.
- Auto-save (Settings → General → Auto-save, on by default) writes a file 0.9 s after typing stops, and also saves every unsaved file when Tern's window loses focus, before a message is sent to Claude, and on quit.
- With auto-save off none of that happens: files are written only by ⌘S or when their tab closes, and Claude (which reads the disk) does not see unsaved edits. Before an update installs, Tern saves every file regardless.
- Files changed on disk by someone else (Claude, git, a checkpoint restore, the formatter, a rename) reload in the editor unless they have unsaved edits there; then the editor keeps the user's version and shows a bar "This file changed on disk, and you have unsaved edits." with "Load Disk Version" and "Keep Mine". A file deleted on disk while open has its tab name struck through and a bar "This file was deleted on disk. Saving (⌘S) puts it back." (topic files: changes made outside Tern, Reload All from Disk ⌥⌘Y).

## Back and Forward

"Back" (⌘⌥←) and "Forward" (⌘⌥→) move through the history of places (file and cursor position) visited by opening files and jumping, like VS Code and JetBrains: every jump is a place of its own, also inside the same file (Go to Line, go to definition, a usage, a search hit, a symbol lower in the same file come back with ⌘⌥←); moving on the same line only updates the place. At most 200 places are kept. In a project on another machine Back to a file that is not open any more opens it at the place when it arrives.

## Go to Line

"Go to Line" (⌘L) opens a small box "Line[:column]" ("Enter to go · Esc to close") for the active file.

## Find in File and Replace in File

- "Find in File" (⌘F) opens the editor's own search panel in the active file; "Replace in File" (⌘R) opens it with replace.
- ⌘F while the Claude chat is focused, or with no file open / another view showing, searches the active Claude conversation instead (topic claude).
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
- "Add Cursor Above" (⌘⌥↑) / "Add Cursor Below" (⌘⌥↓): another cursor on the line above / below each cursor (Sublime Text preset ⌃⇧↑ / ⌃⇧↓; in the JetBrains preset also double-tap ⌥ and hold it, then ↑ / ↓, as in IntelliJ). ⌥-click adds a cursor where you click, ⌥⇧-drag selects a block. "⌘-click in code" (Settings → Shortcuts) can make ⌘-click add a cursor too (Sublime Text's way) instead of going to the definition.
- "Next Error" (F2) / "Previous Error" (⇧F2): jumps to the next / previous diagnostic (wrapping); none: "No problems in this file".

## Reformat Code

"Reformat Code" (⌘⌥L) saves the file and runs the project's formatter: Pint (PHP), Prettier (JS / TS / CSS / HTML…), ruff or black (Python), rustfmt (Rust). The first use in a project may show "Setting up the formatter (first time only)…". Then the file reloads and a toast says "Formatted with <tool>", or shows the error (first 140 characters). "Reformat on save" (Settings → Editor, off by default) does it on every ⌘S. In a project on another machine (another Mac, a Tern Server, a codespace) the toast says "Formatting on the other machine…": the save goes there first, the formatter of that machine runs there (set up there the first time, never on this device), and the editor shows the formatted text (if you typed meanwhile, your text stays; saving it then asks which version to keep).

(0.8.4) When the project has no formatter of its own (no `vendor/bin/pint`, no project Prettier…; asked where the
project is) and the file's language helper can format (gopls, clangd, jdtls, Intelephense, the CSS / HTML / JSON / YAML
helpers…), Reformat Code formats with the helper instead: the edits go into the editor (one ⌘Z, nothing saved behind
it) and the toast says "Formatted with <helper>" or "Already formatted (<helper>)". Otherwise it sets up Tern's
formatter as before.

## Language servers (language helpers)

- Languages and the helper Tern uses (0.8.4; Settings → Language servers lists them all): PHP → Intelephense, plus
  Laravel LSP (`laravel/lsp`) in a project with an `artisan` file (routes, views, config keys; also for Blade files);
  TypeScript / JavaScript (TSX, JSX, `.mjs .cjs .mts .cts`) → vtsls (an already installed typescript-language-server is
  used too); Vue → Vue language server; Svelte → Svelte language server; Python → basedpyright (an installed Pyright is
  used too) with the project's virtualenv; Go → gopls; Rust → rust-analyzer (the heaviest: 1.5–3 GB on a medium
  workspace); Java → Eclipse JDT LS (needs JDK 21 or newer: the project's JDK of Settings → Runtimes, else the JDK path
  of Settings → Runtimes, else one found here); Kotlin → JetBrains' Kotlin LSP (installed by you: Tern cannot set it up); C / C++ / Objective-C → clangd;
  CSS / SCSS / Less, HTML, JSON → the VS Code language servers (vscode-langservers-extracted); YAML →
  yaml-language-server; Bash / shell → bash-language-server.
- Optional: files open and edit without one. A server starts the first time a file of its language opens in that project, one per project and language. It is looked for and started in the background (typing, hover and completion never wait for it); a completion, hover or ⌘-click asked while it starts is answered when it runs. Servers stop when the project closes, and those of a project not used for 10 minutes are stopped. A stopped server starts again by itself at the next completion, hover, ⌘-click or command in any open tab, and every open file of its language is opened in it again (errors come back). A server that ends by itself (a crash) starts again the same way; one that ends by itself 3 times within 3 minutes is left alone for 2 minutes and the status bar says "<server> stopped by itself 3 times in a few minutes".
- The server always works on what you see: a tab's text is sent while you type, a closed tab is closed in the server (it reads the file from disk again), and files changed on disk by anyone (Claude, git, a terminal, the file tree) are told to it twice a second (`workspace/didChangeWatchedFiles`: made, changed, removed), so a class Claude just made or `git pull` brought is found. When changes were too many to keep (a huge checkout) or the watcher had to start again, the server is told every file of its language changed since its last look, and the ones removed. Several servers and the other machine's file tree share one watcher per folder: one ending never stops another's changes. Only the files of its language and their project files count (PHP: `.php`, composer.json / composer.lock; TypeScript: `.ts .tsx .js .jsx .mjs .cjs .vue`, package.json, tsconfig.json; Python: `.py .pyi`, pyproject.toml…; Rust: `.rs`, Cargo.toml / Cargo.lock; Go: `.go`, go.mod; Java: `.java`, pom.xml, build.gradle…; C / C++: sources, headers, compile_commands.json). An open file that changed on disk reloads (no unsaved edits) and the server gets its new text.
- Paths with any characters work: scoped packages (`node_modules/@types/…`), folders like `app/[id]/`, spaces and accents (`~/Développement`): definitions open the right file and their errors show.
- Where Tern looks: Tern's own folder `~/.tern/servers` first (what it set up), then the project's own copy
  (`node_modules/.bin`, `vendor/bin`), then for Rust `rustup which rust-analyzer`, for C / C++ Xcode's clangd, then the
  login shell's PATH (read once: servers installed with nvm, Homebrew or asdf are found even when Tern was started
  from the Dock). TypeScript uses the project's own `typescript` package if present.
- The project's runtimes (Settings → Runtimes, topic run) are used by its helpers: the chosen Node comes first on PATH
  for the npm-based ones (Intelephense, vtsls, Vue, Svelte, CSS / HTML / JSON, YAML, Bash), the chosen JDK runs JDT LS,
  the chosen Python virtualenv is basedpyright's environment (else the project's `.venv`, `venv`, `env` or Poetry's).
  A helper already running keeps what it started with: Restart it in the helpers' menu (or reopen the project).
- Big downloads ask first (0.8.5): opening a file whose helper is missing installs the small ones by themselves
  (npm and Composer ones), but for C / C++ / Objective-C (clangd, about 100 MB), Java (Eclipse JDT LS, about 50 MB),
  Rust (rust-analyzer, about 15 MB), Python (basedpyright with its own Node, about 40 MB) and Go (gopls, built with
  Go) a card above the editor asks first: "Set up C / C++ / Objective-C support? Downloads clangd (about 100 MB)"
  (", on the other machine" for a remote project) with "Set up" (installs it, as below) and "Not now" (the card does
  not come back for that language until it is installed from Settings → Language servers or the helpers' menu).
- Set up by Tern on first use: the first time a file of a language opens and its helper is not found, Tern installs
  it (a big one after "Set up" on the card above) where the project is, into `~/.tern/servers` (never system-wide, never with sudo): npm packages
  (`npm install --prefix ~/.tern/servers …`), basedpyright with pip into its own virtualenv there, gopls with
  `go install` (its program into Tern's folder), Laravel LSP with `composer global require` (Composer's home in
  Tern's folder), rust-analyzer with `rustup component add` (else a download), clangd and Eclipse JDT LS as release
  downloads checked against their SHA-256 (a file that does not match is deleted, never run), unpacked beside Tern's
  folder and put in place only once complete (clangd is found where its release unpacks, `c/clangd_<version>/bin/clangd`;
  a cancelled or broken set-up leaves the old one as it was, and a folder without its completion mark counts as not
  installed, so Install repairs it). One set-up at a time per folder: the npm-based helpers (PHP, TypeScript, Vue,
  Svelte, CSS, HTML, JSON, YAML, Bash) share one, so a second waits ("Waiting for another helper's set-up to finish
  before …"). Closing one project stops a set-up only when no other project (or member of a remote one) waits for
  it. The status bar shows
  "<helper> · setting up…" with a spinner and the step ("Installing Intelephense with npm…", "Downloading clangd…",
  "Checking…", "Unpacking…") in the helpers' menu; when it is ready the open files of that language get it. What it
  needs is checked first, with a plain message: "Node 18 or newer is needed for Intelephense (this machine has 16.20)
  — Install Node (https://nodejs.org)" (also Python 3.8 for basedpyright, Go 1.21 for gopls, PHP 8.2 and Composer for
  Laravel LSP, JDK 21 for JDT LS); the menu's "Get it" opens that page. A failed set-up is tried again at once with
  "Try again" in the menu or Install in Settings, and by itself at the next file of that language a minute later at
  the earliest (never in a loop).
- Status bar: the file's helper with a dot: green running, amber "· starting" or a spinner "· setting up…", red
  "· install" (missing) or "· error", grey "· off". A tap opens the helpers' menu ("Language helpers"): the file's helper
  and its state (with Install / Try again / Turn on / Get it), then every helper running for the project with its
  memory ("612 MB", read with `ps` where it runs, every 2 seconds while the menu is open; "· on the other machine") and
  "Stop" (it starts again when you work on a file of its language), and "Settings…". Helpers still stop by themselves
  after 10 minutes in another project.
- Python: the project's virtualenv is found the way VS Code finds it (`.venv` of uv / Poetry in-project / `python -m
  venv`, `venv`, `env`, then Poetry's own folder for the project) and its interpreter is given to basedpyright, so
  imports of its packages resolve; only open files are checked (memory).
- In a project on another machine the helper is looked for, set up and run on that machine (its login PATH, its
  runtimes, its `~/.tern/servers`); Settings → Language servers lists that machine's helpers ("Asking the other
  machine…") and Install installs there. An older Tern there knows only PHP's, TypeScript's, Python's and Rust's: "The
  other machine runs an older Tern: update Tern there for <helper>".

## Language-server features

- Completion pops up while typing (after letters, digits and `_ . $ > : \ /`); "Basic Completion" (⌃Space) asks for it explicitly.
- Hover shows type / documentation; diagnostics underline errors and warnings.
- "Go to Declaration" (⌘B, or ⌘-click): jumps to the definition, at its line and column. Several definitions (an overloaded or twice-defined name) are listed in Search Everywhere's Text tab, each with its line's text, to pick one; none: "No declaration found for “word”" (⌘B). Without a language server's answer (none for the file, not running yet, or it found nothing) Tern first resolves the exact target where the project is (0.8.4): a PHP class through Composer's rules (composer.json `autoload` / `autoload-dev` PSR-4, and after `composer install` vendor/composer/autoload_psr4.php and autoload_classmap.php), through the file's `use` lines (aliases, `use A\{B, C}` groups) and its namespace; a JS / TS / Vue import (the module string or a name it imports) to its file: relative paths (extensions, `index` files, `./a.js` that is `a.ts`), tsconfig / jsconfig `paths` and `baseUrl` (through `extends`), packages in node_modules (`types` first, `exports`, `module`, `main`) and `@types`; a Python import (`from a.b import c`, `import a.b as x`, relative `from . import y`) to its module in the project, its `src` or its virtualenv's site-packages. Else its own symbol reader: every class, interface, function… of that name in the project, found in the background (the window never waits; these are Search Everywhere's symbols, read once and kept up to date by the file watcher, freed when the project closes or after 15 minutes unused).
- "Go to Type Declaration" (⌃⇧B): the declaration of the type of the symbol at the cursor (the server's `typeDefinition`); several are listed; none: "No type declaration found here".
- "Go to Implementation" (⌘⌥B): one result opens; several are listed in Search Everywhere's Text tab; none: "No implementation found".
- "Find Usages" (⌥F7): all references including the declaration, listed in Search Everywhere's Text tab (a fixed list with each line's text, from the editor for open files; Enter opens one at its line); none: "No usages found for “word”". Without a language server's answer (0.8.4) it lists the name's text matches instead: every whole-word, same-case occurrence in the project's files (Find in Files' search, where the project is, up to 1000), with the note "Text matches for “word” (no language helper answered): every whole-word “word” in the project" above the list.
- "Show Context Actions (Quick Fix)" (⌥⏎; ⌘. in VS Code and Zed; also ⌘. / ⌃. in the editor and Find Action): the language server's quick fixes and refactorings for the cursor or selection (with the problems on those lines), in the editor's own menu at the cursor; ↑ ↓ and Enter (or a tap) applies one: its edits go into the editors of open files (one ⌘Z each, unsaved edits kept) and into files not open where the project is; an action with a command runs it in the server (edits it asks for are applied the same way). None: "No quick fixes here". Without a running server: "The language helper is not running for this file (see the status bar)".
- "Problems" (⌘6; ⌘⇧M in VS Code and Zed; also the status bar's count ✕ errors ⚠ warnings): a popup listing every problem the project's language servers reported, grouped by file (errors first in each, with line:column and the server's name), "Problems — N errors, M warnings"; a tap or Enter opens the place. Most servers report the files you open. None: "No problems…". A stopped server's problems leave the list with it.
- "Rename (symbol, or a file in the tree)" (⇧F6): a "Rename" box filled with the name under the cursor, taken from the editor (unsaved edits included), for the new name ("Enter renames it everywhere (language server) · Esc to close"; the "Rename" button does the same). The server computes the edits on what the editors show; files open in a tab are changed in their editor (unsaved edits kept, saved like any edit: auto-save or ⌘S, ⌘Z undoes), files not open are changed on disk where the project is; toast "Renamed (N places)" (files that could not be changed are named). With the file tree focused, ⇧F6 renames the selected file instead (topic files).
- "Parameter Info" (⌘P): the signature of the call at the cursor in a small popup at the top of the editor; click or Esc closes; none: "No parameter info here".
- Without a server for the file, Go to Implementation, Rename and Parameter Info say "No language server for this file (see Settings ⌘,)"; while it is still starting they say "The language server is starting… try again in a moment" (Find Usages lists text matches, see above).
- A server's edits (rename, reformat) that insert several texts at one place keep the server's order.

## Claude and the editor

- "Send Selection to Claude" (⌘⌥K): puts `@relative/path#Lx-y` plus the selected code (if under 60 lines) into the Claude message box; with no selection `@relative/path `. The user sends it.
- Selecting text with the mouse shows an "Ask Claude" button that does the same.
- Claude sees the open file, cursor and selection with tern_view, and opens a file at a line with tern_open. With tern_action it can run navigation commands in the editor (e.g. GotoLine, Find, GotoDeclaration, FindUsages, GotoNextError, CollapseRegion, Back, NextTab, SaveAll) but no command that changes the text; Claude edits files with its own file tools, and the editor reloads them.

## Previews

The editor has no Markdown preview. Mermaid diagrams and HTML that Claude writes in the chat are rendered in the chat (topic claude); web pages open in the Web panel (topic web).

## Remote projects

Files of a project on another Mac open and save over the connection (the 5 MB limit applies); changes made there (by Claude or others) are fetched again like local ones. Formatter and language server run on that machine: Reformat Code formats there; the server there hears about files changed on that machine's disk from that machine itself (also with no device connected); a rename changes files that are not open on that machine; ⌘B / ⌘-click without a server (Composer's rules, imports, symbols), Find Usages' text matches and the lines of Find Usages are found there; File Structure and the breadcrumbs' symbols are read there (your unsaved text is sent with the question); a language helper is set up there (its steps shown here) and its memory is read there; Reformat Code asks there whether the project has a formatter before the helper formats. A jump into a file that is not open yet (definition, usage, search hit, symbol, Back) opens it at its line when it arrives. Starting there: "The language server is starting on the other machine…".
