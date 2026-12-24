# Files and the file tree

The file tree (left of the editor) shows the project's folders and files and is where the user manages them: select with click / ⌘-click / ⇧-click / arrows, make new files and folders, rename, duplicate, copy / cut / paste (also to and from Finder), drag to move, drop from Finder to copy, Move to…, Move to Trash with ⌘Z to put back, copy paths, reveal in Finder, open a terminal or a search in a folder, and hand files to Claude. Everything also works in a project on another Mac (the work runs on that Mac). Claude can move, rename and trash files the same way with the tool tern_files.

## Showing the tree

- Rail Folder button, or "Toggle Project Panel" (default ⌘1), shows / hides it. "Agent Mode: hide the file tree, give Claude the room" (⌘⌥A) hides it and maximizes Claude.
- It is shown only while the center view is the Editor (Databases / Docker / Web show their own side panel there). The rail Folder button or ⌘1 returns to the Editor with the tree; hiding such a view does not bring the tree back (0.17.1).
- Header: project color dot, project name, and the git branch.
- Width: drag its right edge (160–520 px).

## What the rows show

- Folders first, then files, each sorted alphabetically ignoring case. Only `.git` and `.DS_Store` are hidden; dotfiles (`.env`, `.github`…) are shown. Ignored folders such as node_modules are shown too.
- Each file has a small type badge: PHP, BLD (.blade.php), TS, TSX, JS (js/jsx/mjs), PY, RS, { } (json), MD, ENV (.env, .env.*), YML, SQL, TML (toml), CSS, HTM, SH (sh/zsh), LCK (*.lock, package-lock.json), XML, JVA, KT (kt/kts), PRP (.properties), VUE; every other known file (about 450 extensions and names such as Dockerfile, Makefile, go.mod, LICENSE, .gitignore) shows its extension in up to 3 letters (MP3, PNG, ZIP, GO, C++, WF2…) in the colour of its kind: source code blue, markup pink, data and settings orange, text grey, images green, audio violet, video orange-red, archives yellow, fonts purple, documents light blue, programs and binary data grey; else TXT.
- Space with a file selected in the tree: Quick Look (as in Finder).
- Git state colors the name with a letter: M amber (modified), A green (added), U green (untracked), D red (deleted), R blue (renamed). A collapsed folder that contains changes gets an amber dot.
- A clay dot marks files Claude changed in this project. The file open in the editor is highlighted; selected rows are light blue.

## Selecting (click, ⌘-click, ⇧-click, arrows)

- Click a file: selects it and opens it in the editor, but the keyboard stays in the tree (arrows, Enter, ⌘C… keep working); click into the editor to type.
- Click a folder: selects it and opens / closes it.
- ⌘-click adds or removes a row from the selection. ⇧-click selects the range from the last clicked row (the anchor) to this one.
- ↑ / ↓ move the selection (with ⇧ they extend it). → opens a folder; ← closes an open folder, or on a file jumps to its parent folder. Enter renames (only with exactly one row selected). Esc clears the selection.
- Actions without a selection use the file open in the editor.

## Keys in the tree

These act on the selected files while the tree has keyboard focus:
- ⌘C Copy, ⌘X Cut, ⌘V Paste (into the selected folder, or the selected file's folder, or the project root), ⌘Z puts back the last batch moved to the Trash. These keys are fixed.
- The shortcut actions "Duplicate Line (in the file tree: the files)" (default ⌘D), "Delete Line (in the file tree: files to the Trash)" (default ⌘⌫) and "Rename (symbol, or a file in the tree)" (default ⇧F6) act on files when the tree has focus: Duplicate duplicates the first selected file or folder, Delete Line moves the selection to the Trash (with the same checks as the menu), Rename starts renaming (one item only). (0.18.2) "Generate…" (a new file there), "Move…" (Move to…), "Safe Delete" (to the Trash) and "Copy Reference" (the path) act on the tree's files too, and ⌘⌫ deletes files in the tree in every preset. Their keys follow the user's shortcut settings, and the right-click menu shows the current key.

## By touch (0.7.2)

- The selected row has a "⋯" button: the same menu as a right-click (every action of the menu below). The tree's
  header has "⋯" too: the project's own menu (New File…, New Folder…, Add Files…), as a right-click on empty space.
- "Select Several" in the menu: each tap adds a file to the selection or takes it out (as ⌘-click); "Done" in the
  tree's header ends it.
- "Add Files…" in the menu copies files or folders from anywhere into that folder (the file picker; as a drop from
  Finder).
- The name box (New File…, New Folder…, Rename…) has ✓ (keep, as Enter) and ✕ (throw away, as Esc).
- After Move to Trash the status bar's message has "Undo" (for 6 seconds; ⌘Z in the tree as before).

## Right-click menu

Right-click a row (it becomes the selection unless it was already selected; with several rows selected the menu is about all of them). Right-click on empty space in the tree is about the project root and shows fewer items. Items, top to bottom:
- "New File…", "New Folder…", "New file with Claude…" (in the clicked folder, or the clicked file's folder, or the root).
  (0.9.1) Under them, for the project's languages (its root has go.mod / go.work, Cargo.toml, or Python files):
  "Go File…", "Rust File…", "Python File…": the name box with the extension already in it,
  the cursor before it. A new `.go` file (from these or New File…) starts with its `package` line: the package of the Go
  files next to it, else the folder's name (letters and digits, lower-case; `main` when that is not a name); written
  where the project is. Rust and Python files start empty.
- On items only: "Rename…" (↩; only with one item), "Duplicate" (shows its key), "Copy" (⌘C), "Cut" (⌘X).
- "Paste" (⌘V).
- On items only: "Move to…", "Move to Trash" (red, shows its key), "Copy Path", "Copy Relative Path".
- On items of a project on another machine (0.9.1): "Download Here", "Download to…" (see "Download Here and Download to…").
- (0.18.0) On one file: "Open with Default App"; on an HTML file also "Open in Tern" and "Open in Browser".
- "Reveal in Finder" (not shown for projects on another Mac), "Open Terminal Here", "Find in This Folder…", "Reload from Disk" (0.9.1; on empty space it shows the Reload All from Disk key).
- "Ask Claude about this" / "Ask Claude about these" / "Ask Claude about the project" (on empty space).

## New File… and New Folder…

- A name box appears in the tree under the target folder (the folder opens). File placeholder: "File name, e.g. utils.ts (folders/ are made too)"; folder placeholder "Folder name".
- Slashes make intermediate folders: `lib/utils/date.ts` creates `lib/utils/` and the file.
- Enter creates it: a new file opens in the editor, a new folder opens in the tree; the new item is selected. Esc cancels.
- An empty name, ".", ".." are ignored. A name that exists gives "<name> exists already".

## Rename…

- Enter, ⇧F6 (Rename) or "Rename…" opens a name box on the row with the name selected up to the extension (the whole name for folders), as Finder does.
- Enter renames, Esc cancels. A "/" in the name is refused: "A name cannot have a slash (use Move to… or drag it)". A name already taken is refused ("<name> exists already"), except a change of upper / lower case only.
- Open tabs of the file (or of files inside a renamed folder) follow: unsaved edits are saved, then the tab reopens at the new path. Expanded folders and the selection follow too.
- After renaming a code file (rs, ts, tsx, js, jsx, mjs, py, php, java, kt, go, rb, swift, c, h, cpp, hpp, cs, vue, svelte, scala, dart, m, mm, ex, exs) or any folder, a bar under the tree shows "old → new" with an "Update references" chip and ×. "Update references" puts into the Claude message box: "I renamed / moved `a` to `b`. Find and update every import, path and reference to it in this project (code, configs, docs), then check it still builds." The user then sends it. × dismisses the bar.

## Duplicate

Copies the first selected item (or the open file) next to itself with a free Finder-style name: "report copy.pdf", then "report copy 2.pdf"…. Folders are copied whole. Runs in the background with progress.

## Copy, Cut, Paste (also with Finder)

- Copy / Cut put the files on the macOS clipboard too, so they can be pasted in Finder. Toast "Copied N items (paste here, or in Finder)" / "Cut N items…".
- Paste uses Tern's own copy or cut if the Mac clipboard has not changed since; otherwise it pastes whatever files Finder (or another app) copied. Nothing there: "Nothing to paste: copy files here or in Finder first".
- Cut then Paste moves the files and clears Tern's clipboard. Copy then Paste copies. A move to or from another Mac copies everything first and removes the originals only after everything arrived (so a failed transfer leaves them where they were).
- Pasting into the folder the files came from keeps both (a "copy" name) without asking.
- Files of a project on another Mac: Copy / Cut work inside Tern at once; for Finder they are first brought to this Mac (into `~/.tern/clipboard/<id>/`), with "Bringing files here…" progress under the tree, then "Copied (paste here, or in Finder)".

## Drag and drop

- Drag rows (a multi-selection drags all selected rows) onto a folder row, onto a file row (= that file's folder) or onto empty tree space (= the project root): they move there. A folder cannot go into itself or one of its own subfolders; dropping into the folder it is already in does nothing. Folder rows highlight while something is dragged over them.
- Drag files or folders from Finder or the desktop onto a folder row, file row or empty space: they are copied there (never moved).
- (0.18.2) Dropped elsewhere: in the middle (editor, tab bar, any view, also a web page that does not take files itself, a window of its own) they open in tabs, where they are, nothing is copied; a folder opens as a project. On Claude's chat they are attached to the message (topic chat); on a terminal their paths are typed, not run. The place that takes them is marked while dragging. Rows of the tree dropped there do the same.
- Out of Tern (0.9.1), as from Finder: drag a row (several selected rows drag together) past the window's edge (0.12.0: a file tab no longer does this: dragged out of its bar it gets a window of its own, topic app) and it becomes a macOS drag. Drop it on the Desktop, a Finder window, Mail, a browser's upload box or any app that takes files. While the pointer stays in Tern's window it is Tern's own drag as before; brought back and dropped on the tree it still moves the rows into that folder. Under the pointer: each file's icon and name (macOS shows how many for several).
  - This Mac's files: Finder copies them (the green +); with ⌘ held Finder moves them (Finder's own rule), and the tree and the tabs of the moved files let go of them. (0.18.1) A moved file with text that is not saved keeps its tab and its text, and the status bar says so ("… was moved out · its unsaved text is still in its tab"); saving makes the file again at its old place.
  - A project on another machine (another Mac, a Tern Server, a codespace): Finder gets a file promise (as from a browser or Mail): it names the place, then the files come from the other machine into it, folders whole, with "Downloading <name>… X%" under the tree and the message "Downloaded to <folder>: <name>" with "Show in Finder" and "Open". A name taken where it is dropped is never replaced ("name (2)"); a folder of the other machine comes only with plain names inside it (a path with `..`, or one that would lead out through a link, is refused and the download stops with an error). Always a copy (⌘ does not move another machine's files).
  - Limits: Tern's window must stay open until such a download is done; dropping another machine's rows back on Tern's own window outside the tree does nothing.

## Open with Default App, Open in Tern, Open in Browser (0.18.0)

- "Open with Default App" in the right-click menu of a file's row and of its tab opens it in the app the device uses for it. A file of another machine is downloaded first (as Download Here), then opened: changes made in that app stay in the downloaded copy. A viewer of a Tern Server, who may only watch there, does not have it, nor the downloads.
- An HTML file also has "Open in Tern" and "Open in Browser" (topic editor, "HTML files").

## Download Here and Download to…

(0.10.1: "Download Here" was "Download Here".)

For files and folders of a project on another machine (0.9.1), the way browsers download:
- "Download Here": into the folder of Settings → Files "Downloads go to" (the Mac's Downloads folder unless changed). A name taken there is never replaced: the new one is "name (2).ext", then "(3)" ("a.tar.gz" becomes "a (2).tar.gz"). The name is taken for good the moment the download starts (a file that appears there meanwhile, from another download or another app, is kept; the new one takes the next number), and nothing already there is ever deleted; a download that fails removes only its own part-written file. With "Ask where to save each download" on it asks, as Download to… does.
- "Download to…": always asks: a save panel (name and folder; macOS asks before replacing a file there, and only then is it replaced) for one file, a folder picker ("Download Here") for several items or a folder.
- Where: the right-click menu of rows of a remote project (with several rows selected: all of them), the card of a file that is not text ("Download Here" and "Download to…" buttons, topic editor), and Find Action "Download Here" / "Download to…" (the selected rows, else the open file; tern_action Tern.DownloadToMac / Tern.DownloadTo). For this Mac's own files they say "Nothing to download: these files are here already".
- Folders come whole (every file inside, in 1 MiB pieces). Progress under the tree: "Downloading <name>… X%" or "Downloading N items… X%". When they are there the status bar says "Downloaded to Downloads: <name>" (or "Downloaded N items to ~/Desktop") with "Show in Finder" (selects it in Finder) and "Open" (its default app); errors are said there too.
- Dragging rows out of the window to Finder downloads them the same way (see Drag and drop).

## Name clashes (Replace / Keep both / Skip)

When pasted, dropped or moved items have names that already exist in the target folder, a card asks: "N names are already in <folder>" (or "1 name is…") with up to 6 of the names, and buttons "Cancel", "Skip those" (only the clashing ones are left out), "Keep both" (clashing ones get a "copy" name) and "Replace" (red; the existing items with those names go to the Trash first, then the new ones take their place; ⌘Z in the tree, or Finder's Put Back, brings the old ones back. Nothing is deleted for good. If they cannot be moved to the Trash: "Could not replace: …" and nothing is copied or moved).

## Copy / move progress

Copies and moves run in the background; a bar under the tree shows "Copying N items… X%" or "Moving N items… X%". At the end the moved / copied items are selected and a toast says "Copied N items" / "Moved N items". Moving code files shows the "Update references" bar (see Rename…). Open tabs of moved files follow them.

## Move to…

A dialog "Move N items to…" with a filter box ("Move to which folder? Type to filter") listing the project's folders (the root first; .git, node_modules, target, vendor, .next, dist, build, .gradle, .idea, __pycache__, .venv, Pods, DerivedData are left out; at most 200 shown). Click a folder to move there (same clash card as above). Cancel closes it.

## Move to Trash and ⌘Z (delete)

- Items go to the macOS Trash (Finder's "Put Back" works too). The project folder itself cannot be deleted.
- One plain file goes immediately: "Moved 1 item to the Trash · ⌘Z in the tree puts it back".
- Several items, a folder, or a code file (or folder) that other files still mention first show a card "Move N items to the Trash?" with the names (up to 6), "⌘Z in the tree, or Finder's Put Back, brings them back.", and buttons "Cancel" / "Move to Trash" (red).
- The mentions check: in a git project, Tern searches the tracked files (`git grep`) for the item's name without extension as a whole word (names shorter than 3 letters are not checked). Each hit shows in amber: "X is mentioned in N files: a, b, c, …", the card gets a red border, and a third button "Ask Claude to clean up first" puts into the Claude message box: "I want to delete `x`. Other files still use it: update or remove those uses so nothing breaks, then delete it." Outside a git repository there is no mentions check.
- Open tabs of deleted files close.
- ⌘Z in the tree puts back the last batch ("Put back N items"); each further ⌘Z goes one batch earlier; with nothing left: "Nothing to put back". ⌘Z only works while the tree has keyboard focus (click a row first).

## Copy Path, Copy Relative Path, Reveal in Finder

- "Copy Path": the absolute path (for another Mac's project, the path on that Mac). Toast "Path copied".
- "Copy Relative Path": relative to the project root. Toast "Relative path copied".
- "Reveal in Finder": shows the item in Finder. Not offered for projects on another Mac.

## Open Terminal Here, Find in This Folder…

- "Open Terminal Here": a new terminal tab named after the folder, started in that folder (on the other Mac for a remote project). Topic terminal.
- "Find in This Folder…": opens Search Everywhere on the Text tab limited to that folder; a scope chip with the folder name and × shows it, and × widens the search to the whole project. "Find in Files" (default ⌘⇧F) with the tree focused does the same for the selected folder. Topic search.

## Claude and files

- "Ask Claude about this / these / the project": puts `@relative/path` references (or `@` the project root) followed by " — " into the Claude message box and opens the Claude panel; the user types the question.
- "New file with Claude…": a dialog "New file in <folder> with Claude" with the box "What should the new file do? Claude picks the name and follows the project's style". Enter puts into the message box: "Create a new file in `dir/`: <what>. Pick a fitting name, follow this project's existing style and conventions (look at nearby files first), and wire it in where needed." Esc or Cancel closes it. (Messages placed in the box are not sent automatically; the user sends them.)
- "Update references" after a rename or move, and "Ask Claude to clean up first" before a delete (above).

## tern_files: Claude moving, renaming and trashing files

Claude should prefer the tool tern_files to `mv` / `rm` for the user's files: open tabs follow a move or rename, and trashed items go to the Mac's Trash where the user can put them back with ⌘Z in the tree.
- `{"op": "move", "paths": [...], "to": "folder"}`: moves the paths into that folder (created if missing).
- `{"op": "rename", "paths": ["one/path"], "to": "newname"}`: a name without "/" renames in the same folder; a path moves it there. Exactly one path.
- `{"op": "trash", "paths": [...]}`: to the Trash; the user sees "Claude moved N items to the Trash · ⌘Z in the tree puts them back".
- Paths may be relative to the project or absolute; everything (also `to`) must be inside the project, and the project folder itself cannot be trashed.
- A target name that exists is refused ("X exists already"); there is no clash card. tern_files does not run the mentions check and does not show the "Update references" bar: after moving or renaming code, Claude should update imports and references itself, and before trashing code check for uses.
- It asks the user first (an Allow card) unless allowed. In a project on another Mac it acts on that Mac with that Mac's paths.
- (0.18.1) A file (or a folder with one) that has text the user did not save is not trashed: tern_files answers "Not moved to the Trash: the user has unsaved text in …". With Auto-save on, what waits is saved first. Ask the user to save or discard it, then trash it.
- New files and copies are not part of tern_files: Claude writes files with its normal tools.

## Reload from Disk (0.9.1)

Right-click (or the selected row's ⋯) → "Reload from Disk": on a folder, that folder and every folder shown open under it are read again (files made or removed outside Tern appear or leave), open files in it without unsaved edits take the text on disk (with unsaved edits the "changed on disk" bar shows, as below), pictures and cards follow, git's colours and search's file list (Go to File, Search Everywhere) are read again; message "Reloaded <folder>". On a file: that file and its row. With several rows selected: each of them. On empty space in the tree: the whole project, the same as Reload All from Disk (⌥⌘Y, "Reloaded from disk"). In a project on another machine that machine lists and reads again (its own search list follows its watcher); this window only shows the answer.

## Files changed by others

Changes made outside Tern show by themselves (0.5.11): files and folders made, renamed, moved or removed in Finder, a terminal, by git, by Claude's shell commands or by any other program. Tern watches the shown project folder (macOS file events): a moment after a change (one batch, so a git checkout or npm install is one reload) the folders the tree shows are read again (a removed folder leaves the tree; closed folders are read when opened), git's colours follow (changes inside dependency, build and cache folders such as node_modules, .venv, vendor, target, build or dist, known by name, and inside a folder git already shows as new, do not read git's status again; at most once a second, in the background), and open files reload. An open file with unsaved edits keeps them and shows a bar "This file changed on disk, and you have unsaved edits." with "Load Disk Version" and "Keep Mine" (the next ⌘S writes yours over it). An open file deleted on disk shows its tab name struck through in red and a bar "This file was deleted on disk. Saving (⌘S) puts it back." with "Close Tab"; a file renamed outside Tern shows as deleted in its tab and under its new name in the tree. Coming back to Tern (the window comes to the front) reads every shown folder, git's status and open files again. By hand: the ↻ button at the right of the tree's header ("Reloaded from disk"), File → Reload All from Disk, or ⌥⌘Y (Find Action: "Reload All from Disk"). Claude can run it with tern_action "Synchronize".
Projects on another Mac: that Mac's Tern watches the folder and this window asks it what changed every 2 seconds while Tern is in front (only while connected), so files made there (by its user, its Finder, a terminal, Claude) show here; and files written from here show in that Mac's own Tern window the same way. With an older Tern on the other Mac, the tree is read again when Tern comes to the front and with the reload button. Open files of another Mac's project reload by themselves too when they change there and have no unsaved edits here.

## Projects on another Mac

Folder listings and every file operation (new, rename, duplicate, trash and put back, Move to…, the mentions check) run on the other Mac. Copy and move work in every direction: within that Mac (done there), from this Mac or Finder into the remote project (uploaded in pieces with progress), from the remote project into a local project or to Finder (downloaded with progress), and between two different Macs (through this one). Cut / paste between Macs, in every direction, removes the originals after everything arrived. "Reveal in Finder" is hidden; "Copy Path" gives the other Mac's path. Topic remote. With no Tern window showing Claude's session, Claude's tern_files works on the machine itself, inside the folder Claude runs in (links that lead out of it are refused).
- Renaming or moving a file that is open in a tab (⇧F6, drag, Move to…): its editor opens again under the new name (saving, language server and colours follow the name) with its unsaved edits carried over; a picture or card follows it too. A tab whose file was missing shows it as soon as the file is there again.
- (0.18.2) Renaming or moving a file or folder of the project also changes the imports that name it, when its language helper can
  (Python's do, and TypeScript / JavaScript's; PHP's PHPantom and Go's gopls do not), as one step: the move and the changed files have one "Undo"
  in the message. All of it happens or nothing. While the helper is asked, "Asking for the import changes…" shows; one that does not answer
  within 10 seconds is not waited for: "Renamed, but <helper> did not answer: check the imports", with "Undo". No helper running, or nothing to change: the file is only moved. The same on another
  machine, and when Claude moves a file with tern_files.
