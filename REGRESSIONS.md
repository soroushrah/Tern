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

## Remote projects

18. **Works the same on a remote project**, or says clearly why not: files, terminals, Claude, language servers, build,
    project settings (SDKs), databases, and every new feature. The other Mac's config and network are used when the
    work runs there; the UI says which Mac (0.1.19 – 0.2.3).
19. **Never hangs** waiting for the other Mac: time limits, and the UI keeps responding (install on the host hung Tern,
    0.1.18).
20. **Connecting with a password works**, and a refused Mac is not knocked on again by background work (0.1.18).

## Claude and permissions

21. **Ask or Auto.** Anything Claude can change offers Off / Ask / Auto, and Auto never applies on prod without a
    Commit (Claude's database changes, 0.2.2).
22. **Trust and permission prompts appear in the chat** (folder trust in stream mode, 0.1.18).
23. **Live tests with real Claude** pass before any change to how Claude is started (live_stream tests).

## Sounds and background work

24. **Background checks only run when their feature is on** (git sounds off → no watcher, 0.1.16), and they find nested
    repositories (0.1.18).
25. **New shortcuts** show in Settings → Shortcuts and can be changed and reset (0.1.21).
