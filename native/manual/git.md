# Git, review and commit

Tern shows the project's git state everywhere (branch, changed-file count, colored names in the tree), shows change bars in the editor's gutter as you type (with Revert and Stage for one change), annotates a file with git blame, keeps a Local History of every file (with or without git), has a Review view of every change as a diff where the user can revert selected lines, reject or stage a file, edit beside the diff and commit all, and can play sounds when a push, a new tag or a pull / merge request happens. There is no branch switcher, pull / push button or commit-history view in Tern: those are done in a terminal tab or by asking Claude.

## Where git state shows

- Branch: the file tree header and the status bar (branch icon + name).
- Status bar: "clean" or "N changed" (every untracked file counts).
- Rail Review button badge: the number of changed files ("99+" above 99).
- File tree: M amber, A green, U green (untracked), D red, R blue; collapsed folders with changes get an amber dot (topic files).
- tern_view tells Claude the branch and the number of changed files.
- Git status refreshes after saving, switching project, rename / move / trash in the tree, commit, and Review actions. Changes made outside Tern (a commit in a terminal) show after the next of those.
- A folder that is not a git repository shows no branch and no changes.

## Change bars in the editor (0.9.1)

As in VS Code and JetBrains, the gutter of every file in a git repository shows what changed against HEAD, between the line numbers and the text (breakpoints stay left of the numbers): a green bar for added lines, a blue bar for changed lines, a short red mark where lines were deleted. The same marks show on the left of the scrollbar. Tern compares with HEAD (VS Code compares with the staged version when the file is staged: Tern keeps it simple, always HEAD, like JetBrains' default).
- They follow the text as you type (compared again 300 ms after the last key, in the background) and after a save, a commit, a checkout or a Review action (git's state is read again).
- Files that git does not track (new, ignored) and files outside a repository have no bars; a new file that is only staged shows all its lines as added. Files above 2 MB get no bars.
- A tap or click on a bar opens a popup at that place: "N added lines", "Changed lines: before" or "N deleted lines" with the lines as they are in HEAD (14 at most, "… N more"), "Revert", "Stage this change", "↑" / "↓" (the previous / next change), "✕", and "i of n". Clicking outside closes it.
  - "Revert" puts HEAD's lines back in the editor: an edit like typing, so ⌘Z takes it back (toast "Reverted this change"); auto-save writes it as usual.
  - "Stage this change" stages that change alone (the staged text with that change put in, written to the index with the file's mode kept; files without a final newline, CRLF files, changes at the start or end and deletions all stage exactly; toast "Staged this change"). It fails with "Could not stage this change: the staged version of these lines differs from HEAD" when the index already differs there, and "This file has a merge conflict: resolve it first" during a conflict. Review still compares with HEAD.
  - Revert and Stage act on the bars of the text as it is now: tapped while the bars are catching up with typing (or another machine's answer is on its way) they do nothing and say "Changes moved, try again".
- "Next Change" / "Previous Change" (JetBrains' ⌃⌥⇧↓ / ⌃⌥⇧↑ in every preset, VS Code's ⌥F5 / ⇧⌥F5 in the VS Code preset; also the Git menu and Find Action) move the cursor to the next / previous change of the file (round the file) and open its popup; "No changes in this file" when there are none.
- Remote projects: the comparison, staging and reverting's lines are made on the machine that has the project (the editor's text goes there, only the changes come back).

## Annotate with Git Blame (0.9.1)

"Annotate with Git Blame" (Git menu, Find Action; no default key, as in IntelliJ) toggles, for the file shown:
- a column left of the editor with each line's commit date and author ("2026-12-01  Ann Smith"; a run of lines from one commit shows it once, then "·"); lines not committed yet say "Not committed yet" (amber); commits of the last 7 days are brighter;
- the current line's blame, faint, after the end of the line ("Ann Smith, 2 days ago · its summary"), as GitLens and JetBrains' inline blame do;
- the status bar's chip with the current line's author and age.
A tap on a line of the column (or on the status bar chip) shows its commit: summary, message, author <mail>, date, short hash, the files it changed (12, "and N more"), "Copy hash" (toast "Commit hash copied") and "Close". Blame is `git blame --porcelain` of the editor's text, run on the machine that has the project and kept for the same text and HEAD; it is read again 300 ms after you stop typing. A file not in a repository says "This file is not in a git repository" and Annotate stays off.

## Local History (0.9.1)

As in JetBrains, Tern keeps versions of every file of a project, git or not, on the machine that has the project:
- every save (from the editor, from any device for a remote project), and every change Tern notices on disk (Claude, git, another app; while the project is shown or watched), each source named: "Saved", "Changed on disk". A file changed on disk again and again is kept at most once per 30 seconds (its state at the end of that time). A change on disk of a file listed in `.gitignore` (the project's `.gitignore` files and `.git/info/exclude`) is kept only when the file was saved in Tern before;
- labels for big moments: "Before Replace in Files" (each file Replace in Files changes, before it is written), "Before Claude's edit" (the file as it was when Claude's Edit / Write tool call arrived; best effort, the copy is made a moment later), "Before revert" (the editor's text before a version was put back).
- One copy per content (deduplicated by hash), compressed, in Tern's own folder (`~/.tern/native/history/` on that machine, per project), kept 30 days and at most 100 MB per project (the oldest go as soon as a new version passes 100 MB). Never kept: files over 2 MB, binary files, secrets and logs (`.env*`, `*.key`, `*.pem`, `id_rsa`-style keys, `credentials`, `auth.json`, `*.log`), and folders such as .git, node_modules, vendor, target, dist, build, cache, storage, logs and tmp.
"Show Local History" (Git menu, Find Action) opens over the editor: "Local History: <file>", the versions newest first ("Today 14:02:11", "Yesterday 09:10", "Dec 3, 14:02" with the source or label), the chosen version against the editor's text ("older version on the left, the editor's text on the right"; "This version is the same as the editor's text."), "Revert to this version" (puts it in the editor as an edit: ⌘Z takes it back; the text before is kept as "Before revert"; toast "Reverted to this version") and "Close". With none yet: "No versions yet. Tern keeps one each time the file is saved or changes on disk."

## Review (changed files)

- Open: rail Review button, "Review Changes" (default ⌘⌥D; the user can change it in Settings → Shortcuts), tern_open `{"view": "review"}` or tern_action Tern.ReviewChanges. Pressing it again (or "← Back to editor") returns to the Editor.
- Default content: the working tree against HEAD, with untracked files shown as new files. Other contents opened from the Claude chat: one turn's changes (its checkpoint diff) or a worktree session's branch (topic claude); their title shows in the header.
- Left: the changed files with +N / −N; click one to focus it (the others fold).
- "Side by side" / "Unified" switches the diff layout (unified by default).
- Empty: "No changes" / "The working tree matches HEAD."
- In a project on another Mac the diff is made on that Mac ("Reading the changes on the other Mac…"), and revert / reject / stage / commit run there.

## Review actions (working tree vs HEAD)

- "↶" in the gutter at each change (0.7.2; in the Review of your working tree against HEAD): a tap reverts that change
  alone (no selection needed; also on a tablet); the status bar's "Undo" puts it back. New, deleted and renamed files
  have none (Reject file is their way: a revert there would delete the file).
- "Revert selection": select changed lines by dragging over the line numbers ("Select the changed lines to revert (drag over line numbers)"), then click: the hunks touching those lines go back to HEAD. Toast "Reverted N changes", or "No change in the selected lines".
- "Edit file" / "Done editing": opens the focused file in an editor at the right (45 % of the width) to fix it while looking at the diff; the diff updates as it saves.
- "Reject file": puts the focused file back to HEAD; an untracked (new) file is deleted. Toast "Reverted <name>". There is no undo for this except git itself.
- "Stage file": `git add` on the focused file ("Staged <name>"). The Review still compares with HEAD, so staged changes stay listed.
- "Commit all…": opens the commit dialog.

## Commit

- The dialog "Commit N changed files" with a "Commit message" box, "Cancel" and "Commit all" (Enter). It runs `git add -A` then `git commit -m <message>`: every change, including untracked files, is committed. An empty message does nothing. Toast "Committed" or the git error (first 120 characters).
- Open it from Review's "Commit all…", or Claude with tern_open `{"view": "commit"}` (it only opens the dialog; the user types the message). There is no default shortcut for it.
- There is no partial commit, amend or push in Tern's UI: use a terminal tab or ask Claude (Claude runs git through its Bash tool).

## Worktree sessions

"New Claude Session in a Git Worktree" (default ⌘⌥W) starts a Claude session in its own git worktree and branch. Its Review shows "Discard" (red: removes the worktree and its branch and closes the session; toast "Worktree discarded") and "Merge" ("Merged" when done) instead of the file actions. Details: topic claude.

## Git sounds

Settings → Sounds has three rows, each with the chosen sound's name or "None", "▶" (play), "✕" (remove) and "Choose…":
- "Push": "when a push leaves this Mac: by Claude, Tern's terminal or any other app".
- "New tag": "when a tag is made here (tags that come with a fetch or pull stay silent)".
- "Merge request": "when Claude opens a pull or merge request (gh pr create, glab mr create)".

Details:
- "Choose…" accepts mp3, m4a, wav, aiff, aif, aac or caf; Tern keeps its own copy in `~/.tern/native/sounds/` and plays it once.
- Pushes and tags are noticed by watching the open local projects' repositories (and git repositories nested up to 5 folders deep, skipping node_modules, vendor, target, dist, build, .git, .next, Pods, .gradle) once a second: a push shows up in the remote-branch logs, a tag as a new tag file. Tags arriving with a fetch or pull, and tags packed by git, stay silent.
- Claude's own successful Bash commands also count: `git push` (not when it says "Everything up-to-date"), `git tag <name>` (not listing, deleting or verifying), `gh pr create`, `glab mr create`, and a push with `-o merge_request.create`. Claude Code's own "pushed" and "pull request created" events play the Push and Merge request sounds too.
- Each sound plays at most once per 5 seconds. Nothing is watched while no push / tag sound is set, and turning one on does not play for past events.
- Repositories of projects on another Mac are not watched, but Claude's commands in their sessions still play sounds here (they are read from the chat).

## What Claude can do

- Read the branch and change count with tern_view; show the user the Review with tern_open `{"view": "review"}` or tern_action Tern.ReviewChanges; open the commit dialog with tern_open `{"view": "commit"}`.
- Run the editor's git actions with tern_action: VcsShowNextChangeMarker / VcsShowPrevChangeMarker (the next / previous change of the shown file, with its popup), Annotate (blame on / off), LocalHistory.ShowHistory (the shown file's Local History). Reverting or staging one change and reverting to a version are the user's taps.
- Do any git work itself with its Bash tool (status, diff, commit, branch, push, pull, rebase). Tern's tree, status bar and Review pick up the result.
