# Regressions: bugs people reported, to check in every new feature

Every bug a user reported is a rule here. Before a release, go through this list **for each new or changed feature**
(not only the place where the bug first appeared): test it, preferably with a UI test, and look at the real app.
When a new bug is reported and fixed, add it here in the same change.

## Layout and looks

1. **Long names fit.** Project, connection, database, table, tab and file names shorten with "…"; they never push a
   button out of view (DB panel, 0.2.2).
2. **Narrow windows.** Content fits sideways; no button half visible, no lines on top of each other (Settings, 0.1.19).
3. **Panels resize.** Every side panel can be resized by dragging its edge, and the width is kept (DB panel, 0.2.2).
4. **The main action is easy to find.** A view's main action (for example "New SQL") is a clear button, not only a small
   chip that shows after expanding something (0.2.2).
5. **Pointer cursor** on everything clickable (0.1.18).
6. **Text can be selected and copied** where people would expect to copy it (0.1.18).
7. **Empty middle gives way.** When a view has nothing open in the middle, Claude or the terminal takes the middle,
   as with no file open (DB view, 0.2.2).
8. **Popups are on top.** Nothing native (a web page, a terminal) covers a popup, menu or question; an approval or
   "Allow" card is in front and noticed (remote Allow card, 0.1.18).
9. **No nagging cards.** Status goes in a quiet badge, not a card that keeps coming back (changed files → Review badge,
   0.1.19).

## Navigation

10. **Rail buttons always act.** Clicking a rail button while another view is open switches to it (folder button from
    Databases did nothing, 0.2.2). Opening a file from anywhere shows the editor.
11. **Switching projects loads its content** (files did not load for the first project, 0.1.17). Each project shows its
    own tabs (database tabs, terminals, sessions).
12. **The red X quits after asking**, also in full screen (it hid Tern, or did nothing in full screen, 0.1.16 / 0.2.2).

## Data and state

13. **Nothing is lost when a project closes.** What a user sets up for a folder (database connections, consoles, and
    future bookmarks or Docker servers) belongs to the folder, not the project tab: it comes back when the folder is
    opened again (0.2.3).
14. **Set up once, seen everywhere it should be.** A second Tern window on the same Mac sees the same setup, and a
    remote project's setup is kept on the Mac that owns the folder, so that Mac's own Tern sees it too (per-Mac store,
    0.2.3).
15. **Settings are saved and survive a restart and an update** (check the state file, not only memory).
16. **Passwords only in the Keychain**, never in Tern's files or on a command line.
17. **One user action never changes another's work.** A read by Claude must not commit the user's waiting changes
    (MariaDB read-only transaction, 0.2.3); one console's changes do not mix with another's (0.2.2).

## Keyboard and native views

18. **A native view never keeps the keyboard.** After clicking in a web page, a click anywhere on Tern (the address bar,
    the SQL console, a search box) types there, and a hidden page never takes typing (SQL console could not be typed
    in after using the web panel, 0.3.0).
19. **The address bar follows the page**: links, forms, new tabs (target=_blank, window.open with or without an address),
    single-page app navigation; query and hash kept (0.3.0).

28. **Standard keys work inside native views.** In a web page, ⌘A / ⌘C / ⌘V / ⌘X / ⌘Z select, copy, paste, cut and
    undo, and Tern's keys (⌘T, ⌘L, ⌘W, ⌘R, ⌘F, ⌘D, ⌘[ / ⌘]) still work; the menu bar (File, Edit, View, History,
    Bookmarks) has them (⌘A and ⌘F did nothing in a page, 0.3.1).
29. **Pages load as in Safari.** A dev server's self-signed certificate loads (localhost, .local, private addresses);
    another site's bad certificate asks, never a white page. The page sees Safari's browser name, so sites do not fall
    back to an old layout or an empty page (localhost:8543 login page, 0.3.1).
30. **Browser tabs are standard.** A + right after the tabs opens an empty tab with the address bar ready (words
    search); tabs shrink and scroll when many, never hide the +; a star bookmarks the page (0.3.1).

## Remote projects

20. **Works the same on a remote project**, or says clearly why not: files, terminals, Claude, language servers, build,
    project settings (SDKs), databases, and every new feature. The other Mac's config and network are used when the
    work runs there; the UI says which Mac (0.1.19 – 0.2.3).
21. **Never hangs** waiting for the other Mac: time limits, and the UI keeps responding (install on the host hung Tern,
    0.1.18).
22. **Connecting with a password works**, and a refused Mac is not knocked on again by background work (0.1.18).

## Claude and permissions

23. **Ask or Auto.** Anything Claude can change offers Off / Ask / Auto, and Auto never applies on prod without a
    Commit (Claude's database changes, 0.2.2).
24. **Trust and permission prompts appear in the chat** (folder trust in stream mode, 0.1.18).
25. **Live tests with real Claude** pass before any change to how Claude is started (live_stream tests).

## Sounds and background work

26. **Background checks only run when their feature is on** (git sounds off → no watcher, 0.1.16), and they find nested
    repositories (0.1.18).
27. **New shortcuts** show in Settings → Shortcuts and can be changed and reset (0.1.21).
31. **Files changed outside Tern show by themselves** (Finder, a terminal, git, Claude's shell commands, the other Mac of a
    remote project): new, renamed and removed files and folders appear in the tree without reopening Tern, and open
    files follow (unsaved edits are never overwritten). Reload All from Disk (⌥⌘Y) and the tree's ↻ always work
    (0.5.11: a file put in the project folder was not seen until Tern was reopened).
32. **A remote terminal keeps up with typing** (another Mac, a Tern Server, a codespace; also through a relay): fast
    typing, a held key, Tab and pastes show at once and in order, never in bursts after a pause. Keys typed while the
    last ones are on their way go together in one message; language servers' input the same (0.7.3: each key waited
    for the server's answer, 3 to 10 keys a second through a relay, and the terminal seemed to lag and freeze).
    Test: `a_remote_terminal_keeps_up_with_typing_on_a_far_server`.
33. **The chat stays where you read.** A row above what you read changing (a subagent's card working in a multi-agent
    run, a tool's result, Claude's activity line) never moves the chat; at the bottom it keeps following new output
    (it jumped to the changing row at every change, 0.7.3). Test: `reading_up_stays_put_while_a_row_above_changes`.
34. **The chips above the message box stay small.** Agents and background tasks are one-line chips of their own
    height, cut with "…"; a background command of many lines shows its first line; an agent shows once (a background
    command made its chip a tall oval and stretched the one beside it, and an agent showed twice, 0.7.3). Test:
    `the_chips_above_the_message_box_stay_one_line`.
35. **Every view's rail button toggles.** Clicked again, Agents, Review, Docker, Web and Databases hide their view, as
    the folder does (Agents stayed open, 0.7.4). Test: `every_rail_button_hides_its_view_on_a_second_click`.
36. **Notes in the chat stay inside it.** A note (a background command finished, compacted, interrupted) is one line
    cut with "…" (a finished command's note carried the whole command and ran past both sides of the chat, 0.7.4).
    Test: `a_long_note_stays_inside_the_chat`.
