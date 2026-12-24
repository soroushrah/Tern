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
29. **A page of your own machines loads.** A dev server's self-signed certificate loads on this device's own addresses
    (localhost, *.localhost, loopback; 0.11.1, as browsers do: the local network's .local and private addresses ask,
    once per run); another site's bad certificate asks, never a white page. The page sees the browser name of the Mac's
    own web engine, so sites do not fall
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

## Language features (0.8.2, plans/ide-audit.md §3)

37. **Any file name works with the language server.** Definitions into `node_modules/@types/…`, folders like
    `app/[id]/`, spaces and accents (`~/Développement`) open the right file, their errors show, and ⌘-click works there
    (only `%20` was decoded: a wrong path, no diagnostics). Tests: `uris_of_scoped_packages_brackets_and_accents`,
    `open_tabs_work_again_after_the_server_stopped`.
38. **Open tabs keep their language features** after the 10-minute idle stop or a crash of the server: the next
    request starts it again and every open tab is opened in it (they held the dead server until reopened). Tests:
    `open_tabs_work_again_after_the_server_stopped`, `a_server_comes_back_hears_closes_and_changes_on_disk`.
39. **The language server never answers from old text.** A closed tab is closed in it; files changed on disk by
    Claude, git or a terminal reach it (a class Claude made is found); on another machine that machine tells it (none
    of this was sent). Tests: `a_server_comes_back_hears_closes_and_changes_on_disk`,
    `the_language_features_of_a_remote_project_run_on_its_machine`.
40. **Rename works on what the editor shows** and never crashes: its box is filled from the editor, open files change
    in their editor (unsaved edits kept, nothing written behind it), others on disk where they are (the server's
    positions were applied to the disk text: wrong characters replaced; a line with accents before the name crashed
    Tern on ⇧F6). Test: `rename_changes_the_editor_text_and_never_crashes_on_accents`.
41. **Every jump lands on its line**, also into a file of another machine that is not open yet (it opened at line 1).
    Test: `a_jump_into_a_remote_file_lands_on_its_line`.
42. **Back comes back from a jump inside the same file** (Go to Line, definition, usage, search hit; only file changes
    were remembered). Tests: `back_and_forward_follow_jumps_inside_one_file`, `cmd_b_without_a_server_lists_every_definition`.
43. **⌘B without a language server never blocks and finds every definition**, classes included, on the machine of the
    project (it read the whole project on the window's thread, or over the network, and a class defined twice gave
    "No results"; each worker thread kept its own copy of the symbols for ever). Tests:
    `cmd_b_without_a_server_lists_every_definition`, `every_definition_of_a_name_is_found_once_for_all_threads`.
44. **Reformat of a remote project runs on its machine** (it looked for, and could install, a formatter on the device).
    Test: `the_language_features_of_a_remote_project_run_on_its_machine`.
45. **Redraws stay cheap.** Settings never looks for language servers at each redraw (rustup ~45 ms each time), and the
    unsaved dots never copy every tab's text per frame. Tests: `redraws_do_not_copy_tabs_or_look_for_servers`,
    `settings_looks_for_servers_once_in_a_while`.
66. **Typing never waits for a language server to be looked for or started** (review 0.8.2): every hover and completion
    asked for its server on the window's thread; a missing one was looked for again there every 30 s (`rustup which`,
    ~45 ms) and a failed one started there every 2 minutes. Both run in the background; a request asked meanwhile is
    answered when the server runs. Test: `a_server_is_looked_for_and_started_off_the_callers_thread`.
67. **Several edits of a server at one place keep their order** (two imports added at one line came out reversed), in
    open editors and on disk. Test: `edits_at_one_place_keep_their_order`.
68. **Changes on disk keep reaching every language server**: one server's end stopped the folder's watcher another
    server or the other machine's file tree still used, a server on another machine could miss its watcher at start,
    and lost changes (a huge checkout) were never told. Tests: `a_watcher_stays_while_anyone_uses_it`,
    `after_lost_changes_the_server_hears_what_changed_since`.

## Search (0.8.2, plans/ide-audit.md §2)

46. **Working is never "No results".** While the project is read, symbols are read or a text search runs, the popup says
    "Indexing the project…", "Indexing symbols…" or "Searching… N files"; an error (the other machine away, a bad regex)
    is shown as the error (a big project showed "No results" for seconds; a remote project's failure showed it for
    ever). Tests: `sx_find_in_files_groups_by_file_and_opens_at_the_match`, `search_runs_on_the_other_mac_and_only_the_top_rows_come`.
47. **Search Everywhere opens at once, every time.** The file list is kept where the project is and follows the file
    watcher; the symbols come in the background and never hold the files back (every opening walked and read the whole
    project again, 3.6 s on 66k files). Test: `the_list_is_kept_and_follows_changes`.
48. **Typing in the popup never lags.** Ranking runs where the project is, off the window's thread, once per query;
    drawing, the arrows and hovering never rank (50–160 ms per key and per hover on a big project).
49. **No silent limits.** Symbols are not cut at 150,000 (now 4,000,000, the project's own files first, said in the
    footer when reached); files that cannot have symbols are never read. Test: `methods_constants_and_more_languages_are_found`.
50. **The obvious file comes first.** Exact path or path end (`input/state.rs`), then the exact name; spaces separate
    parts of the path; `file:line` and `file:line:col` open there. Tests: `the_obvious_file_comes_first_and_spaces_and_lines_work`,
    `sx_go_to_file_takes_spaces_a_line_and_a_column`.
51. **An old search never answers over a newer one** (or over another list such as Find Usages); a newer query stops
    the older search where it runs. Test: `a_newer_search_stops_the_older_one`.
52. **⇧⇧ is a lone double Shift only**: typing two capitals (`IO`, `PDO`) in the editor, the terminal or the popup never
    opens or resets it. Test: `sx_search_everywhere_opens_only_on_a_lone_double_shift`.
53. **Enter before the answer never runs something the user did not see** (`move` + Enter ran Move Line Up on the open
    file while the index loaded): it waits for the answer and opens its first row. Test:
    `sx_enter_before_the_answer_never_runs_an_action_it_did_not_show`.
54. **A match opens at its line and column, selected**; columns count characters, not bytes of a lowercased line.
    Tests: `columns_are_characters_and_options_work`, `sx_find_in_files_groups_by_file_and_opens_at_the_match`.
55. **⌘⇧F is Find in Files everywhere**, the editor included (it opened the file's own Replace bar; the default was
    ⌃⇧F); ⌘⇧R is Replace in Files. Test: `sx_cmd_shift_f_opens_find_in_files_and_cmd_shift_r_replace_in_files`.
56. **Recent Files are the files recently opened** (kept with the project), not only the open tabs. Test:
    `sx_recent_files_keeps_files_whose_tab_closed`.
57. **Replace in Files never writes over unsaved edits**: an open file changes in its editor (one ⌘Z), the others where
    the project is, each checked against the file as it is then, with Undo. Tests:
    `sx_replace_in_files_previews_and_keeps_unsaved_edits`, `replacing_checks_each_match_and_can_be_undone`.
58. **A remote project's search runs on its machine; only the top rows come** (the whole index, 30 MB on 66k files, was
    sent on every opening and failed silently past the message limit). Test: `search_runs_on_the_other_mac_and_only_the_top_rows_come`.
59. **Names in any script never crash search** (review 0.8.2): a file or symbol whose name starts with a letter of more
    than one byte (`ü.txt`, `گزارش.md`, `ÜberController`, found by `u`) crashed the ranking, and the app with it (Search
    Everywhere, Go to File, Find Action). Test: `names_with_accents_and_other_scripts_never_crash_the_ranking`.
60. **Another tab of the popup keeps its rows**: Find in Files still running replaced the Files tab's rows with its
    matches; leaving the Text tab stops the search. Test: `sx_another_tab_while_find_in_files_runs_keeps_its_rows`.
61. **A late older search never stops a newer one** on the project's machine (it runs a device's calls side by side:
    "This search is no longer running" for the newest query). Tests: `an_older_start_arriving_late_never_stops_a_newer_search`,
    `search_runs_on_the_other_mac_and_only_the_top_rows_come`.
62. **Unsaved open files follow the file mask and .gitignore** (they were searched, and replaced, whatever the mask
    said). Tests: `sx_unsaved_open_files_follow_the_file_mask`, `open_files_are_searched_only_where_the_search_looks`.
63. **Line 1 of a file with a byte order mark** is found and replaced at the right column (it was one off: Replace left
    it as "changed meanwhile" and opening it selected the wrong characters). Test: `a_byte_order_mark_counts_as_in_the_file`.
64. **A huge match never breaks the results** (`.*` over a minified bundle: 16 MB per match, a remote page over the
    message limit): it is listed short and not replaced, and a page always fits. Test:
    `long_matches_are_listed_short_and_a_page_always_fits`.
65. **Searches and undos are their owner's**, and Replace stays in the project: another member could poll, stop or undo
    them (numbers counted up), and paths with `..` or links leading out were written. Test:
    `searches_and_undos_belong_to_who_started_them_and_replace_stays_in_the_project`.

## Keys (0.8.2, plans/ide-plan.md phase 2, plans/ide-audit.md §4)

66. **An existing user's keys never change by themselves.** A state without a keymap preset is Tern classic: every key
    of the table before presets still does what it did, and only documented additions come on top (Find in Files
    also on ⌘⇧F, #67); only a new install gets VS Code (and the "Where do you come from?" card, once). A state file
    that is there but cannot be read is kept and its user stays an existing one (it looked like a new install: VS Code
    keys and the card). Tests: `tern_classic_is_todays_keys` (against a frozen copy of the 0.8.x table),
    `tern_classic_keeps_todays_keys` (UI), `an_existing_users_keys_never_change_by_themselves`,
    `an_unreadable_state_file_is_kept_and_its_user_is_not_new`.
67. **Find in Files is ⌘⇧F in every preset** (VS Code, JetBrains, Sublime Text, Zed; in Tern classic as well as its
    old ⌃⇧F, which keeps working there, #66), and Replace in Files ⌘⇧R in JetBrains (it was ⌃⇧F / missing, as in no
    JetBrains keymap). Tests: `the_jetbrains_preset_fixes_the_old_differences`,
    `vs_code_keys_open_go_to_file_and_find_in_files`.
68. **A VS Code person's keys do what VS Code does**: ⌘P Go to File (not Parameter Info), ⌘D next occurrence (not
    Duplicate), F12 definition, ⌥↑/⌥↓ move line. Tests: `the_vs_code_preset_has_vs_codes_keys`, `f12_and_cmd_click_follow_the_preset`.
69. **No preset takes a key macOS keeps** (⌘Space, ⌘Tab, ⌘`, ⌘H, ⌘M, ⌘Q, ⌃ arrows…), recording one is refused, and every
    F-key action of a preset has a key without an F-key. Tests: `every_preset_is_safe_on_a_mac`, `keys_macos_keeps_are_refused`.
70. **⌥ keys that type a character are never stolen in text** (German ⌥L = @, ⌥5 = [, ⌥8 = {, ⌥7 = |): in a text box
    the character is typed even when a shortcut has that key. Test: `option_keys_that_type_a_character_keep_typing_it`.
71. **The web view keeps its browser keys** (⌘T ⌘L ⌘R ⌘[ ⌘] ⌘D) while a page shows, whatever the preset gives them to.
72. **Importing another editor's shortcuts only reads its files** and lists what could not be mapped (the web-view
    app's PhpStorm keymap import is back, for VS Code, JetBrains, Sublime Text and Zed). Tests: `the_first_run_card_asks_where_you_come_from`,
    `jetbrains_keymaps_resolve_child_first_as_the_web_app_did`, `vs_code_keybindings_with_comments_become_your_changes`.
73. **Every command is in a menu** (Edit → Find, Go, Code) and in Find Action, with the preset's key: none is reachable
    by a key only. Test: `the_menus_have_find_go_and_code`.

## Languages (0.8.4, plans/ide-plan.md phase 3, plans/ide-audit.md §1 and §3)

74. **Every common language is highlighted** (Go, C / C++, C#, Ruby, Swift, Svelte, SCSS / Less, Lua, Zig, Elixir,
    Dockerfile, Makefile, GraphQL…: the grammars were there, the names not mapped), and every name Tern maps has its
    grammar. Tests: `common_languages_get_their_grammar`, `every_language_name_has_its_grammar`.
75. **Structure and ⌘-click work with no language server** and on remote projects, computed where the project is,
    never on the window's thread: File Structure, the breadcrumbs' symbols, a PHP class by Composer's rules, JS / TS and
    Python imports, Find Usages as labelled text matches. Tests: `outlines_nest_and_know_where_blocks_end`,
    `php_classes_resolve_through_composer`, `js_imports_resolve_to_files`, `python_imports_resolve_to_modules`,
    `file_structure_lists_the_symbols_and_goes_to_one`, `breadcrumbs_show_the_symbol_path_at_the_cursor`,
    `find_usages_without_a_helper_lists_text_matches`, `structure_resolvers_and_helpers_of_a_remote_project_run_there`.
76. **A language helper is set up where the project is, into Tern's folder only** (never system-wide, never sudo),
    with its steps shown; downloads are checked against their SHA-256 and a wrong one is never kept; a missing or too
    old runtime is said in plain words with what to install ("Node 18 or newer is needed for Intelephense…"); a failed
    set-up is never retried in a loop: Install / Try again at once, by itself at the next file of the language a
    minute later at the earliest (it was never retried by itself that session). Test: `a_failed_setup_is_tried_again_after_a_while`. Tests: `servers_install_into_terns_folder_and_downloads_are_checked`,
    `runtimes_are_checked_with_a_plain_message`.
77. **Never a macOS "install the developer tools" or "install Java" dialog from looking for a helper**: Tern never
    runs `xcrun` or the /usr/bin python3 / java stand-ins to look (it checks the real files first).
78. **Off means off**: a helper turned off in Settings → Language servers is stopped and never started for that
    language; the status bar says "· off". Tests: `laravel_gets_its_own_helper_and_off_means_off`,
    `the_helpers_menu_shows_memory_and_stops_one`.
79. **Every running helper's memory is shown with Stop** (read with `ps` where it runs); a stopped one starts again
    when a file of its language asks. Test: `the_helpers_menu_shows_memory_and_stops_one`.
80. **Quick fixes, Problems and helper formatting change the editor's text, not the disk behind it** (one undo per
    file, unsaved edits kept; files not open are changed where the project is), and a project formatter of its own
    always wins over the helper's formatting. Tests: `problems_quick_fix_and_format_with_a_language_helper`,
    `a_workspace_edit_becomes_each_files_edits`.
81. **Nothing installs by itself, and no big download without asking** (0.8.5): package installs, Add / Remove
    package, outdated lists and runtime fixes run only when the user (or Claude, after its Allow card) asks, always in
    a terminal tab the user watches, on the machine that has the project; never with sudo, Homebrew only where it is
    installed (else the download page). A language helper over ~15 MB (clangd, JDT LS, rust-analyzer, basedpyright,
    gopls) is asked first, and "Not now" is kept. Tests: `the_install_bar_runs_the_install_in_a_terminal_tab`,
    `a_big_helper_download_is_asked_first`, `a_missing_runtime_comes_with_its_fix`.
82. **No setting is lost when a setting moves** (0.8.5: a project's JDK / Android SDK path of Settings → Editor moved
    into its runtimes, on the machine that has the project; the paths for all projects, Build memory and Parallel
    builds moved to Settings → Runtimes). Test: `the_old_jdk_settings_move_into_runtimes`,
    `packages_and_runtimes_are_found_and_used_on_the_other_mac`.
83. **A runtime chosen for a project is the one its terminals, tasks, package commands and helpers use**, also after
    the user's shell startup files (brew shellenv, nvm) put another first, and on another machine with no window
    open. Tests: `terminals_tasks_and_helpers_get_the_chosen_runtimes`,
    `zsh_startup_files_do_not_take_the_chosen_runtime_away`, `packages_and_runtimes_are_found_and_used_on_the_other_mac`.
84. **Nothing a project's files say runs as a command** (review 0.9.0): the version a project asks for
    (`.tool-versions`, package.json's `volta.node`, .nvmrc, .python-version, go.mod…) went unquoted into "Install
    <runtime>" (`nvm install 20; curl …|sh`). Only digits and dots count; anything else is ignored. Claude's install
    refuses another version, `dry_run` shows the exact command and every answer starts with it. Package names are
    always in single quotes (zsh's EXTENDED_GLOB read `^`), and a name starting with `-` is refused. Tests:
    `a_projects_wanted_version_never_runs_as_a_command`, `the_manager_comes_from_the_lockfile`, `claudes_tool_picks_the_command`.
85. **One helper set-up at a time per folder** (review 0.9.0): the npm-based helpers (PHP, TypeScript, Vue, Svelte,
    CSS, HTML, JSON, YAML, Bash) all install into `~/.tern/servers` and two npm runs there at once broke it; closing
    one project cancelled the set-up another project (or member) still waited for. Tests:
    `helpers_sharing_a_folder_install_one_at_a_time`, `cancelling_an_install_waits_for_the_last_waiter`.
86. **A downloaded helper is found where it unpacks and is installed whole** (review 0.9.0): clangd's set-up always
    said it failed (its program is in `clangd_<version>/bin/`); a download is unpacked beside Tern's folder and put in
    place only once complete, a cancelled or broken one leaves the old one working, and a folder without its
    completion mark is not an install (Install repairs it). Test: `a_download_is_found_where_it_unpacks_and_installed_whole`.
87. **A terminal of Tern keeps the user's shell history and shell** (review 0.9.0): with a runtime chosen, macOS'
    /etc/zshrc put the history into Tern's startup folder (`HISTFILE` is set back), and ZDOTDIR is
    the user's (none again when they had none). The folder is the user's own (`~/.tern/zsh-shim`, mode 0700, checked:
    it was `/tmp/tern-zsh-$USER`, which another user could make first). A terminal needs no startup folder at all when
    nothing is chosen or the shell finds the chosen one first anyway, and a JDK moved from an older Tern leaves plain
    terminals as they were. Tests: `the_zsh_startup_folder_keeps_the_history_and_is_private`,
    `a_moved_jdk_leaves_plain_terminals_as_they_were`, `zsh_startup_files_do_not_take_the_chosen_runtime_away`.
88. **No runtime choice is lost** (review 0.9.0): runtimes.json that could not be read was written back with only the
    new choice (every other project's gone); now it is never written over (a copy kept, the change refused), writes are
    whole (temporary file + rename) and locked across processes. A remote project's old JDK / SDK field is emptied only
    when the other machine confirms it kept it. Tests: `an_unreadable_choices_file_is_never_written_over`,
    `the_old_jdk_settings_move_into_runtimes`, `packages_and_runtimes_are_found_and_used_on_the_other_mac`.
89. **File Structure reads Rust lifetimes right** (review 0.9.0): `'` started a string, so `&'static str {` lost its
    brace and the blocks after it nested wrong; now `'` is a character only when it closes like one (`'x'`, `'\n'`,
    `'\u{..}'`), in the languages that have them. Test: `rust_lifetimes_and_char_literals_keep_the_blocks`.
90. **Redraws stay cheap in Settings → Shortcuts and the status bar** (review 0.9.0): the editors on this Mac were
    looked for at every redraw and the preset's keymap built once per row; importing read files (and JetBrains' jars)
    on the window's thread; the Problems count copied and sorted every diagnostic per frame. Now: looked at when the
    section opens, built once per preset, imported in the background, counts kept as diagnostics come. Tests:
    `problem_counts_are_kept_as_diagnostics_come`, `the_first_run_card_asks_where_you_come_from`.

## Search (0.9.1)

91. **Gitignored files in the project are found by default** (the owner's projects install component packages into the
    project, gitignored): Go to File, Search Everywhere, Find / Replace in Files, the chat's @ list and ⌘B's fallback
    list every file of the project; only build and cache folders (`.git`, `target`, `dist`, `build`, `out`, `.next`,
    `__pycache__`, `storage/framework`…) and, without "Include libraries", dependency folders (`node_modules`,
    `vendor`, `.venv`, `venv`, `Pods`) are skipped. "Include libraries" adds the dependency folders of every language
    and no other folder; Settings → Editor → "Skip files listed in .gitignore" is the only way to leave gitignored
    files out. Tests: `gitignored_files_are_found_and_libraries_only_when_asked`,
    `find_in_files_reads_gitignored_files_by_default`, `go_to_file_highlights_letters_and_finds_gitignored_files`.
92. **The chat's @ list never reads the whole project on the window's thread nor sends it to the device**: it read
    every path (up to 200,000) on the window's thread for a project here, and downloaded them all from another
    machine. It is ranked where the project is, in the background, and only the top rows come. Tests:
    `the_at_list_is_ranked_and_picks_a_file`, `the_at_list_and_package_search_run_on_the_other_mac`.

## Files out of Tern (0.9.1)

93. **Dragging out of Tern reaches Finder** ("the pointer does not come out of Tern, it goes behind the borders"): a
    tree row or several selected rows (0.12.0: no longer a file tab, which gets a window of its own, the owner's decision; #160) dragged past the window's edge is a macOS drag (file URLs for this
    Mac's files: Finder copies, ⌘ moves; file promises for another machine's: Finder names the place and Tern fetches
    them there, folders whole, never over a file). Inside the window it stays Tern's own drag: rows still move into
    folders (also after leaving the window and coming back), tabs still reorder, Finder's files dropped on the tree
    still copy in. Tests: `rows_and_tabs_dragged_out_of_the_window_become_a_finder_drag`,
    `this_macs_files_go_as_files_and_another_machines_as_promises`,
    `a_promised_file_and_folder_come_from_the_other_mac_into_finders_folder`; a real drag in the app before a release.
94. **A download says where it goes and lets you choose** ("Download to this Mac" went to ~/Downloads silently):
    Settings → Files "Downloads go to" (Change…, default Downloads) and "Ask where to save each download"; "Download to
    This Mac" uses that folder and never replaces a file there ("name (2).ext"); "Download to…" always asks; the
    message "Downloaded to <folder>: <name>" has Show in Finder and Open. The same in the file's card, the tree's menu
    and Find Action; database CSV exports use the same folder. Tests:
    `downloads_go_where_settings_say_never_overwrite_and_say_where`, `settings_files_choose_where_downloads_go`,
    `names_are_never_replaced_but_numbered_like_safari`.

## Editor actions (0.9.1)

95. **New actions take only free keys; an existing user's keys stay** (#66): the 0.9.1 actions (Reopen Closed Tab,
    Switcher, Recent Locations, Split, block comment, all occurrences, cursors at line ends, Organize Imports, Peek
    Definition, case / sort / transpose, Hide All Panels, Go to Test, bookmarks) get each editor's own key in its preset
    and, in Tern classic, IntelliJ's where Tern had none; no old key changes, no key twice, none of macOS's, every
    F-key action a second key (F3 / ⌃⌥M, ⌘F3 / ⌃⌥⇧M, ⌘⇧F12 / ⌃⌥Z, ⌥F12 / ⌃⌥P). In the VS Code, Zed and Sublime Text
    presets ⌃Tab moved from Recent Files to the tab switcher (what ⌃Tab does in those editors). Tests:
    `the_new_editor_actions_have_each_editors_keys`, `tern_classic_is_todays_keys`, `every_preset_is_safe_on_a_mac`.
96. **A split never loses a tab or fights over a file**: one editor per file, so a file that is the tab of two groups is
    live in the group with the keyboard and the other says so ("Show Here"); closing it in one group keeps its editor
    for the other; Close Group moves its tabs next door; a group whose last tab closes goes away; the split is kept
    with the project. Tests: `the_editor_splits_into_groups_and_back`, `split_editor_into_groups_and_back`.
97. **Every new action works by touch** (#73): in a menu (File, Edit → Find, Go, Code → Change Case and Lines, View) and
    in Find Action; the tab switcher and the lists open as tappable lists from the menu; Hide All Panels has a "Show
    Panels (Esc)" button; bookmarks are removed with ✕ in Show Bookmarks. Tests: `the_new_editor_actions_are_in_the_menus`,
    `ctrl_tab_switches_tabs_in_recently_used_order`, `zen_hides_every_panel_and_esc_brings_them_back`,
    `bookmarks_mark_lines_follow_edits_and_are_listed`.
98. **An edit reaches a language helper as the range that changed** (0.9.1): every keystroke sent the whole file to the
    helper, and for a project on another machine over the connection (a letter in a 5,000-line file sent the file). A
    helper that takes ranges gets only the edit, in order; one that takes only whole texts still gets the whole text.
    Tests: `an_edit_is_the_range_that_changed`, `servers_get_ranges_when_they_take_them`,
    `a_remote_server_gets_edits_as_ranges_and_answers_call_hierarchy`.
99. **Reformat Code on a remote project runs there, never on the device** (plan phase 1 #13): the device saves, that
    machine's formatter runs on that machine's path, the editor shows the result; no formatter is looked for, set up or
    run on the device. Test: `reformat_on_a_remote_project_runs_on_its_machine`.
100. **The web view keeps ⌘T ⌘L ⌘R ⌘[ ⌘] in every preset**: a Tern shortcut on one of them (VS Code's ⌘T Go to Symbol,
    JetBrains' ⌘[ / ⌘] Back / Forward) gives the key to the page while a page shows; an editor command on one acts only
    in a code editor. Test: `the_web_view_keeps_its_keys_in_every_preset`.
101. **A helper's set-up can be cancelled, and a cancelled one never counts** (0.9.1): Cancel in the status bar, the
    helpers' menu and Settings stops it for everyone waiting (the package manager or download is stopped), the language
    shows "not set up here" again and it is not started again by itself. Tests:
    `cancel_stops_a_setup_and_it_is_not_started_again_by_itself`, `cancel_now_stops_a_setup_others_wait_for`,
    `a_helpers_setup_has_a_cancel_button`.
102. **A helper on PATH that is too old (or Vue's 3.x) is not used** (0.9.1): an old Intelephense, gopls or clangd on
    PATH (or a Vue language server 3.x, which needs a mode Tern does not run) was started and half worked; now Tern sets
    up its own and says why. Test: `a_helper_on_path_is_checked_for_its_version`.
103. **A runtime change reaches the running helpers** (0.9.1): choosing another JDK / Node / Python for a project left
    its running helper on the old one with no hint; now "Restart <helper> to use <runtime>?" asks (Restart / Later),
    for remote projects too. Tests: `a_runtime_change_offers_to_restart_the_helper`,
    `a_remote_server_gets_edits_as_ranges_and_answers_call_hierarchy`.

## Debugging (0.9.1)

104. **A debug session lives where the project is, never on the device** (hard rule): the debugger, the program and
    everything the session knows run on the project's machine (this Mac, a Tern Server, a codespace, another Mac); the
    window only shows it and sends commands. Closing the laptop keeps the program paused at its breakpoint there; the
    device that comes back sees where it is; a session nobody looked at for 12 hours is stopped (the manual says so).
    Tests: `a_remote_session_runs_on_the_destination_and_survives_the_device`, `a_session_left_alone_is_stopped`.
105. **A click in the gutter toggles a breakpoint and does nothing else**: it never moves the cursor or selects the
    line; right-click and a long press (touch) open the breakpoint menu (condition, hit count, logpoint, disable); the
    Breakpoints list edits them by tap too. Test: `breakpoints_in_the_gutter_and_the_toolbar_debug_a_program`.
106. **Debug keys take only free keys; every F-key one has a key without an F-key** in every preset (Macs use F-keys for
    brightness and sound); Tern classic gets IntelliJ's debug keys only where they were free, its old keys stay.
    Tests: `debug_keys_follow_each_preset`, `tern_classic_is_todays_keys`, `every_preset_is_safe_on_a_mac`.
107. **A debugger's set-up is visible, checked and asked first when big**: a download is checked against its SHA-256
    and never counts until unpacked completely; Delve and CodeLLDB ask first (Set Up / Not Now); Tern never edits
    php.ini (it says how to add Xdebug) and never runs xcrun when the developer tools are missing (it would open
    macOS's install dialog). Tests: `a_debugger_download_is_checked_before_it_counts`, `missing_debuggers_say_what_to_do`.
108. **Debugging never waits on the window's thread**: a local project's changes arrive as they happen, a remote one's
    by a long poll on its own thread; commands, variables, hover values and Evaluate run in the background. Test:
    `debug_keys_and_a_session_started_by_claude` (Claude's tool drives the session, the window follows).
95. **Reload from Disk on a folder reads that folder again** (owner's request, 0.9.1): the tree's right-click / ⋯
    "Reload from Disk" re-lists the folder and the folders open under it, open clean files take the disk's text,
    search's file list is rebuilt; on empty space it is the whole project (= Reload All from Disk); on a file, that
    file. Remote projects: the other machine lists and reads. Test: `reload_from_disk_on_a_folder_and_on_the_project`.

## Git in the editor, Local History, snippets (0.9.1)

109. **Change bars never slow typing and are made where the project is**: the editor's text is compared with HEAD 300 ms
    after the last key, off the window's thread, on the project's machine (only the changes come back); an answer for
    an older text is dropped, and a commit or checkout is seen at the next look. Tests:
    `change_bars_follow_typing_and_the_popup_reverts_or_stages`, `markers_blame_and_history_are_made_on_the_projects_machine`.
110. **Reverting a change or going back to a version is an edit in the editor** (⌘Z takes it back, unsaved edits are
    never written behind the editor); staging one change stages only that change. Tests:
    `change_bars_follow_typing_and_the_popup_reverts_or_stages`, `local_history_lists_saves_and_reverts_to_one`,
    `one_change_is_staged_with_git_apply_cached`.
111. **Tab stays Tab**: it expands a snippet only right after its prefix as a whole word ("elif" is not "if"), moves
    between a snippet's places only inside it; once the cursor leaves the snippet (or Esc) Tab indents again. Tests:
    `a_snippet_expands_with_tab_and_its_places_are_typed_over`, `a_prefix_before_the_cursor_is_found_as_a_word`.
112. **Local History stays small and private to Tern**: one compressed copy per content, 30 days and 100 MB per project
    (oldest first), never build or dependency folders, binary files or files over 2 MB, never its own folder. Tests:
    `old_versions_and_too_much_are_pruned_oldest_first`, `versions_are_kept_once_per_text_newest_first`.
113. **The git and snippet actions take only free keys** (#66): ⌃⌥⇧↓ / ⌃⌥⇧↑ (Next / Previous Change), ⌘J and ⌘⌥T in
    Tern classic and JetBrains (Insert Live Template, Surround With); VS Code's ⌥F5 / ⇧⌥F5 with ⌃⌥⇧↓ / ↑ as the second
    key; no old key changes. Tests: `tern_classic_is_todays_keys`, `every_preset_is_safe_on_a_mac`.

## Review fixes (0.9.1)

114. **A language helper's copy of a file never stays wrong** (review 0.9.1): with only the edit sent (0.9.1), one edit
    lost on the way to another machine (the connection dropped) left the helper's text wrong for good, and rename, quick
    fixes, Organize Imports and formatting then corrupted the file. Now a lost send is counted and every open file is
    opened there again with its whole text at the next edit; the whole text goes again after 200 edits or 2 minutes
    anyway; edits a helper made are applied only to the text and version they were made for (formatting and rename that
    come after the file moved on are refused, quick fixes and renames carry the version they were made for), else "The
    file changed while the language helper worked: nothing was changed, try again". Test:
    `a_remote_server_gets_edits_as_ranges_and_answers_call_hierarchy`.
115. **Stage this change never corrupts the index** (review 0.9.1): a patch without context lost "no newline at end of
    file" (HEAD `a\nb`, editor `a\nb\nc\n` was staged as `a\nbc\n`). Now the staged text is computed (the change put
    into the index's text where HEAD's lines are) and written with `git hash-object` / `update-index --cacheinfo`,
    keeping the file's mode; checked with real git for no final newline in HEAD, in the editor or both, changes at the
    start and end, deletions only, CRLF files, each change alone and all in both orders. Test:
    `staging_keeps_final_newlines_crlf_and_every_edge`.
116. **Revert and Stage act only on the bars of the text as it is** (review 0.9.1): tapped within the 300 ms after typing,
    or on another machine's late answer, they used lines that had moved (and could index past the end and crash). Now
    "Changes moved, try again" and the bars are made again; the project's machine checks the change is one of the text
    it got. Tests: `revert_and_stage_refuse_outdated_change_bars`, `outdated_changes_are_refused_never_past_the_end`.
117. **No snippet body can hang or crash the editor** (review 0.9.1): a project's `${1:x$1}` recursed forever. A
    placeholder inside itself is left out, nesting deeper than 32 is text, an expansion stops at 256 KB;
    malformed bodies stay text. "!" and other prefixes that start with a sign expand only at the start of a word; HTML's
    set is not offered in plain PHP files; the clipboard is read only for a snippet that uses `$CLIPBOARD`. Tests:
    `no_snippet_body_can_hang_or_crash`, `a_prefix_before_the_cursor_is_found_as_a_word`.
118. **Local History never copies secrets or floods** (review 0.9.1): every changed file was copied, `.env` kept 30 days,
    `storage/logs/*.log` and sessions copied on every write. Now never `.env*`, keys, certificates, credentials, logs,
    storage / logs / tmp / cache / dependency / build folders; a gitignored file changed on disk only when it was saved
    in Tern before; a file changed on disk at most once per 30 s (its last state); over 100 MB the oldest go at once;
    the index is read once per project and appended to. Tests: `secrets_logs_and_gitignored_files_are_not_kept`,
    `disk_changes_are_rate_limited_and_the_cap_prunes_at_once`.
119. **A device sends the project's machine only what changed for the change bars and blame** (review 0.9.1): every
    pause in typing sent the whole file. Now the edit since the text sent last (the whole text when that machine does
    not have it), nothing for files over 2 MB. Test: `a_device_sends_only_the_edit_of_its_text`.
120. **Enter in the completion or quick-fix list only chooses** (review 0.9.1): the editor's lists let Enter go on, so a
    new line was typed too (after a completion; before a quick fix, which then landed on the wrong text and is now
    refused as made for an older text). The key is taken and only the list's choice is made. Tests:
    `enter_in_the_completion_list_only_chooses`, `problems_quick_fix_and_format_with_a_language_helper`.
121. **Every tab close goes through the same guard** (review 0.9.1): the ✕ of a tab in the other group of a split skipped
    ⌘W's guard, so a file of another machine with an open "which version to keep" question closed and lost the user's
    text. Now every close (either group, ⌘W, Close Others) asks first and keeps the tab. Test:
    `closing_a_tab_in_the_other_group_keeps_the_same_guard`.
122. **A language helper's formatting is applied only to the text it was asked for** (review 0.9.1): Reformat on save
    applied gopls' / clangd's edits to text typed in meanwhile (in the wrong places). Now the buffer and the helper's
    version must be unchanged, else "Not reformatted: the file changed while its language helper was working. Save again
    to reformat it" (Organize imports on save the same). The helper is told the file's real indentation
    (.editorconfig, else its lines), never a fixed 4 spaces. Tests: `a_late_formatting_answer_is_not_applied`,
    `formatting_options_follow_the_file_and_editorconfig`, `editorconfig_wins_and_the_nearest_value_counts`.
123. **Search never lists logs or Laravel's storage; Replace never touches secrets unasked** (review 0.9.1): with
    gitignored files searched by default, `*.log`, storage/logs, storage/app, storage/framework, bootstrap/cache and the
    public/storage link stay out; Replace in Files leaves `.env*`, keys, certificates and credentials files unticked
    until the user ticks them; a search stops at 300,000 files / 4 GB and the index at 1,000,000 files / 96 MB of names,
    saying so. An older device's unticked "Include vendor & ignored files" still means .gitignore respected. Tests:
    `logs_and_laravel_storage_are_never_listed`, `replace_in_files_leaves_secret_files_unticked`, `secret_looking_files`,
    `a_search_stops_at_its_limit_and_says_so`, `gitignored_files_are_found_and_libraries_only_when_asked`.
124. **A download never deletes what is there and never writes outside its folder** (review 0.9.1): the free name was
    chosen on the window's thread and the download then deleted whatever was at that path; a remote folder's paths
    ("/../x", a link leading out) were trusted. Now the name is taken atomically (O_EXCL / mkdir) when the download
    starts, the next number if taken meanwhile; only plain names under the folder are written, never through a link
    (only the save panel's own Replace replaces). Tests: `a_file_that_appeared_meanwhile_is_never_replaced`,
    `a_promised_file_and_folder_come_from_the_other_mac_into_finders_folder`,
    `a_downloaded_folder_never_writes_outside_itself`.
125. **A ▶ is green only when its test passed** (review 0.9.1): "0 passed … filtered out", "no tests to run", an ignored
    or skipped test showed green. Now a grey ▶ and "No test ran last time"; a test in a module of the program (not the
    library) runs with `--bin`, not `--lib`. Tests: `a_run_where_no_test_ran_is_not_a_pass`, `a_run_with_no_test_is_not_green`,
    `a_test_of_the_program_runs_with_bin_not_lib`.
126. **Stop during a debugger's set-up or build stops it, and nothing starts after it** (review 0.9.1): Stop while
    "Building…" / "Setting up…" only marked the session ended; the build ran on (silently, up to its end) and the
    program was then started anyway. Now Stop gives the session a new id: the set-up is cancelled, the build (its process
    group) ends at once, and the start under way starts nothing. Tests: `stop_while_building_ends_the_build_and_starts_nothing`.
127. **A failed debug start leaves nothing running** (review 0.9.1): a start that failed after the debugger launched the
    program (Django on :8000 crashing while starting) killed only the debugger, and the program kept its port. Now the
    debugger is told `disconnect` with terminateDebuggee, then the debugger's process group and every program it
    reported launching (`process` events) are ended. Tests: `a_failed_start_ends_what_it_launched`.
128. **Add Configuration… never rewrites the project's file** (review 0.9.1): it parsed the file and wrote it pretty-printed,
    losing every comment. Now the configuration is inserted as text at the end of "configurations" (a comma after the
    last one, its indentation); a file whose list Tern cannot find for certain is not touched (said). Tests:
    `add_configuration_keeps_the_users_comments`.
129. **A device never asks a machine for its debugging every frame** (review 0.9.1): with an older Tern there (or no
    link) the state request failed and was sent again on every frame. Now it is asked again after 2 s, 4 s… up to 1 min
    (2 min for "does not know"). Tests: `a_machine_that_cannot_answer_is_not_asked_every_frame`.
130. **Debugging keeps to its own memory and folders** (review 0.9.1): debug builds went into one /tmp folder shared by
    every user and project (now `~/.tern/debug/builds/<project>`, mode 0700); breakpoint answers were matched by position
    in a list that may have changed meanwhile (now by the request's own breakpoints, and an older answer never wins);
    the Debug Console drew up to 1,500 lines every frame (now only the rows in view); each project's console stayed in
    memory forever (now let go 30 min after nobody looks with no session, and when a window closes the project; lines
    over 20,000 characters cut); the 12-hour idle stop could stop a session a window was showing (the window now tells
    the machine every 5 minutes). Tests: `debug_builds_go_to_the_users_own_folder`, `breakpoint_answers_follow_their_request`,
    `the_debug_console_draws_only_what_is_in_view`, `consoles_are_freed_when_nobody_looks`,
    `a_machine_that_cannot_answer_is_not_asked_every_frame`.
131. **A broken or unwanted .venv is never forced on terminals** (review 0.9.1): a .venv whose `bin/python` links to a
    removed Python was activated in every terminal and task (each command failing), and it overrode conda / an active
    VIRTUAL_ENV / pyenv's .python-version. Now only a .venv whose Python runs (checked without running it, remembered),
    never over the user's own environment; Settings → Runtimes says why under Python and offers to make it again.
    Tests: `the_projects_venv_is_used_only_when_it_runs_and_the_user_has_none`, `the_projects_virtualenv_is_found`.
132. **Ruff is not set up and started in every Python project** (review 0.9.1): any Python project without a Black /
    flake8 config got Ruff installed with pip and started. Now only projects that configure Ruff ([tool.ruff],
    ruff.toml, .ruff.toml); Settings → Language servers shows it Off elsewhere, On turns it on for all (`lspOn`); an
    existing "Off" stays off. Tests: `ruff_runs_only_where_the_project_configures_it`,
    `ruff_runs_next_to_the_type_checker_and_offers_its_fixes`.
133. **⌃D deletes forward again in Tern classic** (review 0.9.1): Start Debugging took ⌃D in Tern classic (and Sublime's
    preset), macOS's delete-forward in text. Now ⌃D is Debug only in the JetBrains preset (IntelliJ's macOS keymap);
    elsewhere ⌃⌥D. No new action takes a ⌃-letter text key (⌃A B D E F H K N O P T V Y) where the editor of that preset
    does not. Tests: `text_ctrl_keys_stay_text_keys`, `debug_keys_follow_each_preset`, `tern_classic_is_todays_keys`.
134. **A zip's links are followed as the system follows them** (review 0.9.1): a link was checked only by its text, so
    a chain (`d -> ..`, then `z -> d/..`) could lead outside the folder and a file be written through it. Now each link
    is resolved after it is made (and again at the end) and removed when it leads out; nothing is written through one.
    Tests: `a_zip_keeps_its_links_inside_its_folder`.
135. **A project tab's name is only a label** (0.9.2): renaming a project tab (right-click → Rename…)
    changes only what the tab shows. Its id and folder stay, so its database connections, web pages, sessions,
    runtimes and settings (all tied to the folder or id) stay with it; nothing may ever look a project up by its tab
    name alone. Tests: `a_project_tab_is_renamed_and_only_its_label_changes`, `a_projects_folder_name_on_this_mac_or_another`.
136. **Tern finds `claude` without the person's shell setup** (0.9.3): Account → Sign in and /doctor ran plain `claude`
   in a non-interactive shell and said "zsh:1: command not found: claude" on a Mac whose PATH for `claude` comes from
   .zshrc. Every command Tern runs through a shell gets the folder of the Claude Code Tern found (also on a Linux
   server, where /etc/profile may set PATH outright). Tests use a fake `claude` in a fresh folder, never the
   developer's own setup: a test must pass on a clean Mac and on Linux, not only on the maintainer's Mac.
137. **Workers get their manager's permission mode** (0.9.3): sessions a manager added with `tern_new_session` were in
   Auto-edit while the manager was in Auto. Without a mode they now get the manager's (on this Mac and on a server);
   bypassPermissions only from a manager that has it.
138. **Next / Previous Tab follow where you are** (0.9.3): ⌘⇧] / ⌘⇧[ in Databases jumped back to the editor's files.
   They now switch the tabs of the terminal or Claude (when it has the keyboard), of Databases or Web, else the files;
   the files behave as before. Next / Previous Project (⌃⌘→ / ⌃⌘←; ⌃⌘] / ⌃⌘[ in the VS Code preset, whose ⌃⌘→ is
   Move Editor to Other Group) never take a key a preset already uses.
139. **The file tree follows the open file** (0.9.3): the web-view Tern always showed the open file in the tree; the
   native one lost it (opening a file deep in folders left the tree closed). Settings → Editor → "Always select opened
   file" (on by default), and the tree's target button / ⋯ menu "Select Opened File" when it is off. Also for a file of
   another machine (its folders come later: the tree goes there when they arrive).
140. **A double-click on a project tab only switches to it** (0.9.3): double-click renamed the tab (0.9.2), which got in
   the way when people clicked twice to switch. Rename is in the right-click menu only.
141. **A server start ends only the work it cut off** (0.9.4): a thread a moment after start ended every "working"
   task whose Claude was not running; on a slow machine it also ended a task sent right after the start ("The server
   restarted while it worked on it"; the Linux Intel CI flake of the Go on tests). Only tasks working at start end.
   Test: `a_task_started_after_the_server_came_up_is_not_ended_as_cut_off`.
142. **A background task's card says what runs** (0.9.4): it showed only "Waiting for output…" for a command that
   prints at its end; now its description, kind and how long it has run.
143. **A run never says "done" when a tool was refused** (0.9.5): a Teams reply refused by a rule outside Tern showed a
   green "done" with "I couldn't send". Claude Code's refusals are read: the step fails in red with the reason, and a
   refusal by an outside rule offers "Do it with me".
144. **What an automation does for the person needs their own one Allow** (0.9.5): never given by a save or by Claude;
   new actions turn it off until allowed; automations on before 0.9.5 keep working.
145. **A project's network through a machine never leaks or falls back** (0.9.6): with "Through <machine>", Claude's
   traffic goes through it (Stream and CLI, live streaming onward through it), local MCP servers and localhost stay
   here (NO_PROXY), Bash stays here unless Commands is on (CLAUDE_CODE_SHELL_PREFIX wrapper), and an offline machine
   stops the project's Claude and databases with a plain message instead of using this computer's network.
146. **The one Allow is the only approval** (0.9.7): after the person's Allow, a rule outside Tern that asks for a person
   each time (e.g. a Microsoft 365 "send chat message" that needs approval) still failed every run with "Refused by a
   rule outside Tern" and a "Do it with me" tap: two guards. Claude Code's ask now comes to Tern on stdio and the one
   Allow answers it, every run; a tool the step does not list is still refused. Test:
   `the_persons_one_allow_answers_claudes_ask_each_time`.
147. **Tern needs only Claude Code and git** (0.9.8): pull requests used `gh` (missing on most servers, its own
   login), HTTPS used `curl` (missing on minimal Linux servers: tern_http, automations, the server's update and
   language-helper downloads failed there), memory used `ps`. Now GitHub's API with your GitHub sign-in, Tern's own
   HTTPS (system trust store), /proc on Linux. Settings → Tools shows what each machine has, with Install.
148. **Tests never fail at random on "Text file busy"** (0.9.8): a fake program written and run at once on Linux;
   `fsx::spawn` tries again for a moment (as Go does), and GitHub's tests no longer start a fake curl in the app path.
149. **A database on this computer stays on this computer** (0.9.9): with a project's network through a machine,
   "Databases" sent every connection there, so a database at localhost on this Mac failed (it reached the machine's
   localhost). Each connection now chooses: Directly (default) / Through SSH / Through <machine>.
150. **No account switch happens quietly** (0.9.9): removing a Claude key made the servers that used it fall back
   to the default (a company project could run on a personal account). A key, token or default in use cannot be
   removed; a project whose chosen key is gone does not start ("It does not start on another account by itself").
151. **The account and network in use are always visible** (0.9.9): the account chip in the Claude panel, "via
   <machine>" (red when offline) on the project's tab; both open their dialog when tapped (touch, no right-click needed).
152. **CI never gets faster by testing less** (0.9.9): nextest (each test its own process, no retries), cache saved
   only on main, the Mac app built alongside the Linux servers; every test still runs on every system.
153. **Each test process has its own folders** (0.9.9): with tests in processes of their own (nextest), every
   process used the same test folder for its machine ID, sessions and tabs, so one test's clean-up ended another's
   terminal. Test folders now carry the process id (remote::dir under test, the UI tests' project).
154. **A key or token chosen for a machine reaches every kind of machine** (0.9.10): only Tern Servers got the
   person's key; a Mac running Tern used its own sign-in even when token B was chosen (/usage showed account A). Keys go
   to every machine; on update other Macs keep their own sign-in until chosen; a token goes as a token.
155. **The account chip shows what the machine really uses** (0.9.10): it guessed from the device's settings; the
   machine is asked ("my_account"). A remote project can choose its own account, sent per session, never kept there.
156. **Automations follow the project's network and account with Tern closed** (0.9.10): This Mac's engine did not
   know the choices (they lived in the window); it reads them from the saved state.
157. **Work done before a budget stop is reviewed after Go on** (0.9.10): the task's "before" snapshot was keyed by
   session; a Go on (a new task) started after the stopped one had none of its own, so its review said "nothing
   changed". Snapshots are per task, a Go on inherits its parent's, and they go when the task ends.
158. **Nothing slow while a screen draws** (0.11.1, 0.11.3): Settings → Claude and Settings → Installed tools scrolled
   with a lag. They read the Keychain (a program run) on every frame. Every place that did slow work while drawing
   (the Keychain, settings files, chat pictures, the Run list, saved queries, automation ideas, the Settings index)
   now goes through `core::memo`. Check: a new screen scrolls smoothly, and its render code does no file, Keychain,
   program or network work.
159. **A choice shows its name, and a list that grows is a dropdown** (0.11.2, 0.11.3): the database dialog's "Opens on"
   choices were empty boxes. "SSH goes" and others were rows of buttons, one per machine. Every growing list (machines,
   keys, people, connectors, projects) is a dropdown now. Check: each choice shows its label, and a list of 10 items
   still fits.

## Windows of their own (0.12.0, plans/0.12.0-windows.md)

160. **Tearing a tab off never fights reordering** (the owner's key test): inside its tab bar, and
    wobbling within a margin around it, a drag only reorders; out of the bar the tab becomes a window at once and
    that window follows the pointer; over any Tern tab bar that can hold it (its own, the main window's, another
    window's) a line shows the place, and let go there it joins it and the window made during the drag goes (0.14.1: a
    carried window joins only when let go, never live); let go away from every bar it stays a window; with Settings → General → "Drag tabs out to new windows" off nothing tears off. For every kind of
    tab (file, session, database, web, terminal) and panel (Docker, Agents / Inbox, Review, Debug, Databases, Web),
    in the main window and in a window of its own. Tests: `file_tabs_follow_the_drag_rules`,
    `session_tabs_follow_the_drag_rules`, `database_tabs_follow_the_drag_rules`, `web_tabs_follow_the_drag_rules`,
    `terminal_tabs_follow_the_drag_rules`, `the_docker_panel_follows_the_drag_rules`,
    `the_agents_panel_follows_the_drag_rules`, `the_review_panel_follows_the_drag_rules`,
    `the_debug_panel_follows_the_drag_rules`.
161. **Every key and menu item acts in the window it came from**: in a window of its own ⌘S saves its file (never the
    main window's), ⌘W closes its tab, ⌘F finds in it, ⌘⇧] / ⌘⇧[ switch its tabs, Search Everywhere, Settings,
    questions and messages open there (the window in use); a popup that is open stays where it was asked for. Tests:
    `tabs_move_to_windows_of_their_own_and_back`, `next_tab_switches_the_tabs_of_a_window_of_its_own`,
    `a_session_and_the_database_share_a_window`.
162. **One thing is in one window**: a tab or panel in a window of its own is left out of the main window (never one
    editor or chat drawn twice); asked for in the main window (the tree, a notification, the rail, Claude's
    db_show), its window comes to the front with it. A tab closed elsewhere leaves its window; a window left empty
    closes. Tests: `a_session_and_the_database_share_a_window`, `a_window_whose_tabs_close_elsewhere_goes_away`.
163. **Windows come back where they were, or on screen**: each window's display, place, size and tabs (and the main
    window's place) are kept; a display that is gone opens it on the main display, inside it; tabs that are gone are
    left out. Window sizes are the screen's points, never Tern's zoomed sizes (they came out 10% too large). Test:
    `windows_are_remembered_and_restored`; live: a saved window opened at exactly its place.
164. **Cards and menus stay inside the window, at any width** (owner, 2026-12-18: the update card ran past the right
    edge when its text was long): a flex child holding text has `min_w_0` so its text wraps (one rule, applied in
    every file); menus opened at the pointer are kept inside with `kit::menu_x` (the session menu ran past the edge at
    the default interface size); wide popups have a max width. Test:
    `the_update_card_and_popups_stay_inside_a_narrow_window`.
165. **A web page is always in a window**: a page moves live into the window that shows it, and a window of its own
    closing puts its pages back into the main window first (a page without a window crashes when placed).
166. **A window's red button**: the main window's asks "Quit Tern?" (#12); a window of its own closes with its tabs, as
    closing each would (a file saved; a file with an open question or a console with changes not committed stays
    and says why; a panel goes back to the rail).
167. **Tern never orders Claude to use worktrees** (owner, 0.12.0): the team rules said "code workers get their own
    worktree", a choice turned into a wall. Claude decides (a worktree when several sessions change the same
    repository; a lone worker or a short task needs none), in the server instructions, tern_new_session's description,
    the manager's brief and the manual. Building blocks, no walls.
168. **A worktree works in a project folder that only holds the repository** (0.12.0: the project ~/IDE around the
    checkout ~/IDE/tern gave "not a git repository" for tern_new_session with worktree): a folder outside any repository
    uses the one repository directly inside it; several are named ("say which one (repo)"); none is said plainly.
    `repo` chooses one and never leads out of the project; merge and remove find the repository from the worktree
    itself. The same for the window, automations and a Tern Server's team. Tests:
    `a_project_folder_holding_one_repository_branches_from_it`, `several_repositories_are_named_and_none_is_said`,
    `repo_stays_inside_the_project`, `a_worker_gets_a_worktree_in_a_project_folder_that_holds_the_repository`.
169. **Windows of their own never cost redraws or work by themselves** (review 0.12.0): the pointer moving or a scroll
    over a window of its own redrew every window; going from one Tern window to another ran the "back in front"
    resync (the tree read again, git status) at each click. Now only an event that changed something redraws, and
    Tern is "back in front" only from the back.
170. **A box moved to another window keeps working** (review 0.12.0): a text box hears focus only in the window it was
    made in (gpui-component), so in another window its caret did not show when focused from code and its Focus / Blur
    events did not come (the chat's warm-up). Each box drawn in another window gets that window's hooks (its text,
    cursor and undo kept).
171. **What a window of its own opens for the main window shows there** (review 0.12.0): a file opened from a chat
    window joined the main window's tabs while the main window stayed on Databases (or another project). Now the main
    window shows it, in its project, and comes to the front; a panel in a window of its own shows the project the main
    window shows; the quit question is asked in the main window. Tests: `a_file_opened_from_a_chat_window_opens_in_the_main_window`,
    `a_panel_window_follows_the_main_windows_project`.
172. **A window holding a terminal or a database console comes back** (review 0.12.0: their ids changed at every
    start, the window was dropped and the saved list written over): their ids are kept, and a saved window whose tabs
    are not ready yet waits instead of being lost. Test: `a_window_with_a_terminal_and_a_console_comes_back`.
173. **A click is never lost to a drag** (0.12.0): GPUI makes a press that moves 2 points a drag; a drag that ends on its
    own tab or rail button without leaving the bar is a click on it (a rail button always opens its panel, #10). A
    drag whose button-up never came is forgotten, never carried on by the next press. Test:
    `a_shaky_click_on_a_rail_button_or_a_tab_still_acts`.
174. **git's messages are read in English** (review 0.12.0): Tern matched "not a git repository" / "nothing to commit",
    which a translated git (Linux servers, Homebrew) words otherwise; git runs with LC_ALL=C. Checkpoints keep to the
    folder's own repository (only worktrees look for the one a folder holds); a linked worktree or a link beside the
    repository is never counted as another repository.


## Windows on every display, project windows (0.13.0, plans/0.13.0-plan.md)

175. **Every window place is in one system: the desktop's points** (owner, 0.12.0 on two displays: a tab torn off on
    the second display jumped to the main one, the dragged window missed the pointer, joining a bar failed and blinked,
    near the edges it jumped). GPUI's `window.bounds()` is relative to the window's own display and its displays all
    start at 0,0; it was mixed with macOS' desktop positions. Now windows and displays are read from AppKit (NSWindow
    frame, NSScreen, the pointer's own location) and GPUI's per-display bounds are used only when a window opens, with
    its display. The dragged window keeps the tab under the pointer where it was taken (fixed for the drag), stops below
    a menu bar, and a window made during a drag is never opened and closed at each crossing (0.14.1: once made it stays
    until let go; the desktop is asked in `ui/desk.rs` only, see #223). Tests (faked displays right, left and above, each
    with drag-to-reorder): `tabs_tear_off_and_join_on_a_display_right_of_the_main_one`, `…_left_of_the_main_one`,
    `…_above_the_main_one`, `windows_open_on_the_display_of_their_point`; live: two displays, one left of or above the
    main one.
176. **A tab torn off in full screen stays over it** (owner, 0.12.0: it opened full screen in a new Space). It is an
    auxiliary window (FullScreenAuxiliary, above the others while it follows the drag) and is not asked to be full
    screen at its first show: a window opened from a full-screen Tern window (a drag, Move Tab to New Window) is shown
    only after it is told
    to stay in that Space; an ordinary window again once no Tern window is full screen (0.14.1: a project window, File →
    New Window and a project moved to a new window, gets a full-screen Space of its own instead: #219). Test:
    `full_screen_windows`; live: full screen.
177. **A project in a window of its own is in one window only** (0.13.0, project windows): a project window holds its
    projects as tabs; the main window (its project tabs, Switch Project, Next / Previous Project) leaves them out; a
    project asked for in another window (opened again, chosen in Switch Project) brings its window to the front, never a
    second copy; a project opened in a project window goes there (as This Tab / New Tab say, #226). Tests:
    `a_project_tab_tears_off_into_a_project_window_and_back`, `new_window_opens_an_empty_project_window`,
    `opening_a_project_of_the_window_in_use_shows_it`, `this_tab_replaces_and_new_tab_adds`.
178. **A project tab follows the same drag rules as every tab** (the owner's key test, paired with reordering): inside
    the project tabs a drag only reorders; out of them a project window follows the pointer; over any window's project
    tabs it joins them; a project window's own tabs tear off and come back to its own bars (never the main window's).
    Test: `a_project_tab_tears_off_into_a_project_window_and_back`.
179. **A project window is a whole window with its own context** (0.13.0): what shows the active project in the main
    window (the editor's tabs, the terminal, Claude, panels) shows the project window's own project there; anything
    that looks at "the window drawing now" must count a project window as a whole window (`Wins::is_full`), never as a
    window holding one tab (its editor tabs were hidden as a tab window's); 0.14.1: it asks the window's kind
    (`WinKind`, `Wins::is_whole`). Tests: as #177; `project_windows_are_remembered_and_restored` Each whole window keeps its own file tree scroll and revealed file, its Review (what
    it compares and the view made of it), the focus asked for later, and every shown project folder is watched (review
    0.13.0: they were shared and flipped at every frame between two windows, and only one project's folder was
    watched); a question card (This Tab / New Tab) hides a web page under it, as every card does (#8).
180. **Opening a folder asks where only when a person opens it** (This Tab / New Tab since 0.14.2, #226; with
    "Remember my choice" and Settings → General → "Open projects in"): never for Claude's tools, `tern .`, Finder or an
    empty window, so nothing waits on a question nobody sees (0.14.1: those open a new project tab and close nothing,
    whatever "Open projects in" remembers; 0.14.2: also when they wait for a machine to connect first). Test: `this_tab_replaces_and_new_tab_adds`.

## Machines and recent projects (0.13.0)

181. **Every way of opening a project goes through one function** (`Workspace::open_project_from`): the "+", File →
    Open Folder… and Open Recent, the welcome screen, Switch Project (open and recent rows), the globe's menu, a
    machine's folder dialog, Claude's `tern_remote` open, `tern .` and Finder. A new way to open a project calls it,
    never `add_project` directly, so a choice about where a project opens (a window) is made once. Tests:
    `recent_projects_open_from_the_welcome_switch_project_and_the_menu`,
    `a_machine_stays_connected_with_no_project_and_the_globe_lists_it`.
182. **A machine stays connected until Disconnect** (closing its last project dropped its link, so its Docker, a
    database or a project's network "Through <machine>" stopped working): closing a project never ends a link; a
    machine left connected is connected again at the next start; ⏏ Disconnect is kept (nothing connects to it by
    itself, also not after a restart). Test: `a_machine_stays_connected_with_no_project_and_the_globe_lists_it`.
183. **Connecting never forces a folder**: after Connect the dialog says "Connected to <name>" with Done; a tap on a
    machine that is not connected connects it in place. Test: `a_machine_stays_connected_with_no_project_and_the_globe_lists_it`.
184. **A machine's state and a recent project's state are never looked up while drawing**: "offline" comes from the
    links Tern has (`remote.states`), never a test of each machine; "not found" for a gone folder is looked for in the
    background when a list opens (10 s apart at most). Test: `recent_projects_open_from_the_welcome_switch_project_and_the_menu`.
185. **Everything about machines and recent projects works by touch**: ⏏ Disconnect, Open Folder…, Terminal, Docker
    are visible buttons on the machine's row; Remove from Recent is a visible ✕ on every recent row (right-click is
    only a second way); Clear Recent is a button. Tests: the two above.
186. **A recent project says where it is and what happens when tapped**: a machine's name with each remote entry; a
    machine not connected: dimmed "offline", a tap connects and opens it, and a failure ("did not answer", "not let
    in") is said on its row and in the status bar; a gone folder: dimmed "not found", nothing opens. Test:
    `recent_projects_open_from_the_welcome_switch_project_and_the_menu`.
187. **A machine is usable with no project of it open**: Docker lists every connected machine (`m:<id>` places, not
    only the active project's), and a terminal on it opens with the active project's terminals or below the welcome
    screen. Tests: `a_machine_stays_connected_with_no_project_and_the_globe_lists_it`,
    `a_remote_projects_docker_is_the_other_macs`.

## Automations by words and connectors as MCP servers (0.13.0)

188. **An old state file always opens** (0.13.0): the window's own automations ("automations", "automationsPaused")
    are gone; a state that has them opens with everything else kept, is never set aside as unreadable, and writes
    nothing of them back. Test: `a_state_with_old_automations_still_opens`.
189. **One kind of automation, said in words** (owner, 0.13.0: "no form, like n8n"): New automation is one page (the
    words, Set it up, Ideas with Suggest more, Examples), never a form or "Step by step"; Claude builds it with
    `tern_automate`, saves it Off and says in a few lines what it does and costs; only the person turns it On and
    approves its programs (Claude's tool refuses on / off / approve). Tests: `ideas_are_kept_and_new_automation_is_one_page`,
    `a_machines_automations_and_what_waits_are_shown`, `claude_sets_up_agents_from_the_chat`.
190. **One AUTOMATIONS list**: every machine's automations in one list, grouped under the machine's name only when they
    live on more than one place; Pause all on its header pauses every machine the person owns. Tests:
    `the_automations_list_groups_by_machine_only_when_there_are_two`, `pause_all_also_pauses_the_machines_automations`.
191. **"When a session finishes" never loops**: a session of the project finishing a turn starts the automation (also a
    session of this device's window: the window tells its engine), never a session an automation's own run started or
    keeps ready, never another project's. Test: `a_session_finishing_starts_its_automation_never_its_own_runs`. A stopped or failed turn starts nothing, on this device and on a machine alike (review 0.13.0).
192. **A time is the person's time**: "at 09:00" runs in the maker's own time zone (or its `tz`), a time skipped or
    repeated by daylight saving runs once, a time already past when it is made waits for the next day, and a time that
    is not one of the day never runs and never panics; made or turned on after its time it waits for the next day. Tests: `a_schedule_runs_at_the_users_time_in_their_zone`, `a_daily_time_made_after_its_time_waits_for_the_next_day`.
193. **A connector is a plain MCP server, and no connector is ever dropped**: saved ones of the older kinds are converted
    when the machine reads them (an MCP server under them becomes one and waits for an Approve again), the rest stay
    listed with their name as "Needs setting up again", are never tried or given to a run, and their automations say
    why. Test: `old_connectors_become_mcp_servers_or_say_so`.
194. **A pasted server is read whatever app it was written for, and its token never stays in it**: a URL, a command,
    `mcpServers` / `servers` / `context_servers` JSON, a `claude mcp add` / `codex mcp add` line or Codex TOML; a token
    in env, headers or arguments becomes a variable and the entry says `{{NAME}}`; what cannot be read is said and the
    pasted text comes back. Tests: `every_apps_way_of_writing_a_server_is_read`,
    `tokens_typed_into_an_entry_become_variables`, `a_pasted_server_is_added_its_token_kept_aside_and_tried`.
195. **Try it starts the server as a run would, and never hangs**: its variables filled in, a plain environment, every
    page of tools, each marked reads or changes; a server that never answers is given up after its time with its last
    lines. Tests: `try_it_lists_a_servers_tools`, `mcp_connectors_and_automations_work_over_the_link`.
196. **What a run may change is send, ask or never, and ask is never a silent yes**: ask becomes Claude Code's own ask
    rule (the run waits under Needs you); in Everything mode, where nobody is asked, it is refused instead. Test:
    `what_runs_may_change_is_send_ask_or_never`.
197. **"Tell me while I am away" keeps working and keeps its secret off command lines**: a webhook address with
    `{{NAME}}` headers sent with Tern's own HTTPS; a token typed in is refused; one that chose an old web connector is
    read from it. Tests: `review_v2_a_web_connectors_secret_is_on_no_command_line`, `old_connectors_become_mcp_servers_or_say_so`.
198. **A device never works out what lives on the machine** (review 0.13.0): the Agents view computed a connector's
    "waits for Approve" and its signature on the device, reading files while drawing and, for a connector on another
    machine, hashing the device's own files (it waited for ever, and Approve was refused as "changed"). The machine
    sends both (`sigNow`, `waiting`) when it lists its connectors; the device only shows them.
199. **A server whose tools are not sorted yet cannot change things unasked** (review 0.13.0): a pasted MCP server had
    no reads and no changes listed, so "never" and "ask" held nothing back. Until Try it → Use this list, only runs that
    may send changes get it. A token typed onto a server's command line is kept aside as a variable and the connector
    says that others on the machine could see it there while it runs. Tests: `what_runs_may_change_is_send_ask_or_never`,
    `a_pasted_server_is_added_its_token_kept_aside_and_tried`.

## Model choice and SQL completion (0.14.0)

200. **/model ticks the model that runs** (owner, 0.13.0: a session started with "opus" showed "opus" on its chip, but
    /model ticked "Default (recommended)", also after tapping Opus). The current row came from the built-in list, which
    has only full ids. Now one helper (`core::models`) compares every model and effort: an alias, a full id, a dated id
    and a "[1m]" suffix are the same model (matched through Claude Code's `resolvedModel`); with nothing chosen, Default or
    the model Claude Code reports running; the chip, "Current:", tern_sessions and the team list show what really ran.
    Choosing Default on a running session is sent too (it was not). Tests: `the_model_list_ticks_the_model_that_runs`,
    `the_model_list_ticks_what_was_chosen_and_what_runs` (Claude Code's real list in
    `tests/claude-cli/list_models_values.json`).
201. **Completion never waits on the window or a busy session**: the console's list comes from what is known at once;
    a table's columns and the routines are read once, in the background, on a session of their own (never behind a long
    statement or inside a transaction), and asked again at most every 20 s while missing; they are forgotten on ↻ and
    after a schema change (console or Claude). Tab and Enter in the list only choose. Tests:
    `the_sql_console_completes_tables_and_columns`, `core::db::complete`.

## More databases (0.14.0)

202. **A new type is picked, then only its fields show**: Add opens on the searchable,
    grouped type picker (Enter picks the first match); a server asks host and port, a file its path (no Connect: it
    opens where it is), an address its URL and key. A wire-compatible database is its own tile with its own port and
    name, through the driver of its protocol. Test: `the_type_picker_shows_only_each_types_fields`.
203. **API keys, tokens and the embedding key are secrets like passwords**: Keychain (Linux: the secrets file) as
    "<id>", "<id>#embed"; never in databases.json, the state file or an error message. Test:
    `the_type_picker_shows_only_each_types_fields`.
204. **A database without transactions never changes before Commit when Commit is due** (Redis, MongoDB, InfluxDB,
    vector databases): on staging, prod and manual-commit connections a change (console, grid, Claude) waits in Tern
    and runs at Commit, in order; the first failure stops and keeps the rest waiting; Roll back drops them. Test:
    `changes_without_transactions_wait_in_tern_for_commit`.
205. **Claude's permissions read each database's own language**: a Redis SET, a MongoDB insertOne, InfluxDB line
    protocol or a vector upsert is a change (asked; Auto only when set); FLUSHDB, dropIndex, DROP, `drop <collection>`
    are schema changes; db_query refuses anything that is not a read, whatever the language. Tests:
    `each_language_splits_and_classifies_its_own_way`, the drivers' classify tests.
206. **A record is deleted only after the question**, and the grid's edits of a database without SQL change only the
    edited fields of that record (by its key). Test: `a_vector_collection_finds_similar_records_and_deletes_after_asking`.
207. **The time range is asked of the database by its own clock** (a table with a time column), the chart never draws
    more than 400 points (averaged buckets, said), and nothing about the chart runs while drawing but the points of the
    result already there. Tests: `a_sqlite_file_opens_with_its_chart_and_time_range`, `core::db::chart`.
208. **A file database opens on the machine that has the file**, from the tree's Open in Databases once per file
    (the same file: the same connection). Test: `a_sqlite_file_opens_with_its_chart_and_time_range`.
209. **A connection string works through SSH and a Tern machine** (mongodb://, redis:// in the host field): its first
    host and port are what the tunnel reaches; directly, the driver gets the whole string. Test:
    `connection_strings_give_their_first_host`.
210. **SQL Server text is judged by every statement in it** (review 0.14.0): T-SQL runs `SELECT 1 COMMIT DELETE FROM t`
    with no `;`, so a "read" committed the user's transaction and deleted; `UPDATE … DROP TABLE x` passed as a data
    change. Every keyword outside quotes, [names] and comments counts, GO splits, the strongest kind wins. Test:
    `sql_server_text_is_judged_by_every_statement_in_it`.
211. **db_show never runs with the console's rights** (review 0.14.0): Claude's query to show runs as the guarded read
    (read-only, its own session), so a gap in any classifier cannot write.
212. **A read pragma is one listed pragma only** (review 0.14.0, SQLite): `PRAGMA table_info(t); PRAGMA query_only(0);
    DELETE FROM t` passed as a read. Test: `a_pragma_read_is_one_listed_pragma_only`.
213. **A password inside a connection string goes to the Keychain** (review 0.14.0): `mongodb://ann:pw@…` was saved as
    typed and shown in the connection's name. Test: `a_connection_strings_password_is_taken_out`.
214. **A held change runs in the database it was written for, and browsing never moves a console's database**
    (review 0.14.0): a Redis DEL waiting for Commit ran in the db the user browsed meanwhile. Test:
    `browse_page_run_and_change` (kv).
215. **A record is changed or deleted by its key, taken when the card opens** (review 0.14.0): a reload under an open
    card made "Delete it" delete another record.
216. **Flux that may write in any spelling is a change** (review 0.14.0): `to(…)` unpiped, `w = to`, imports such as
    http or experimental. Test: `flux_that_writes_in_any_spelling_is_a_change`.
217. **A result's chart is made once, never per frame; a JSON view draws at most 100 documents; more than 4 series are
    a dropdown** (review 0.14.0, #158 / #159).

## Windows and a session's model (0.14.1)

218. **A session's Claude always starts with the session's own model and effort** (the owner, 0.14.0: "it changed by
    itself to Sonnet"; a session with no choice let Claude Code pick at each start while Tern showed the app's default,
    and the turn's model was read from the last of every model it used, a subagent's). One function decides
    (`Workspace::start_choice`: its choice, else Settings → Claude's; Default on purpose = Claude Code decides) for every
    start: a message, a resume after a restart or an update, a new effort or mode, the helper, the CLI engine, a
    machine (its list follows `/model`). A click is kept at once and confirmed by Claude Code, else said to apply from
    the next start. The running model is read from Claude Code's own replies (each one's `model`), shown per turn and
    on the chip; when it differs from the session's (also Claude Code's silent fallback at a usage limit, its issues
    3434 / 33790) the chat says so once per change and asks once per start to switch back, said on confirmation. Tests: `a_session_starts_with_its_own_model_every_time`,
    `a_model_click_is_kept_confirmed_and_never_lost`, `the_machine_keeps_a_sessions_new_model`,
    `a_session_starts_with_its_choice_else_the_apps_default`.
219. **This Window replaces, New Window is separate** (0.14.2: the question is now This Tab / New Tab, #226; This
    Tab keeps everything said here about This Window; New Window's separate window is File → New Window now) (the owner, 0.14.0: This Window added a tab; New Window's window
    looked "added as a tab, attached"). Opening a project in a window that shows one asks This Window / New Window: This
    Window closes the shown project as closing it does (files saved; work going on, such as Claude
    working, a console with changes not committed or a running task, is asked about first: Close Project goes on,
    Cancel leaves everything as it was; a file of another machine with an open question keeps it) and opens the new
    one in its place; New Window is a separate project window, cascaded at the size
    of the window in use, never glued over a full-screen window (it gets its own full-screen Space), and it goes with no
    other window on ⌘M or the Dock. A project Claude or the `tern` command opens is a new tab: nothing closes. One rule
    for all (`OpenIn`, `Opening::placement`, `goes_with`). Test: `this_tab_replaces_and_new_tab_adds`.
220. **The only tab of a window moves that window** (the owner, 0.14.0: dragging the main window's only project tab left
    an empty "Open a folder" window). A window's only top-level tab (a window of tabs with one tab, a project window or
    the main window with one project) is a window drag area like the title bar: macOS moves the window; never a new
    window, never an empty one; let go over a bar that can hold it, it joins it (the main window never joins). Test:
    `the_only_tab_of_a_window_moves_it` (also every kind in `*_follow_the_drag_rules`).
221. **A window move is smooth: one mover** (the owner, 0.14.0: a lone tab's window lagged and jumped a pixel or two).
    Tern's windows own their title-bar strip (`app_owns_titlebar_drag`), so macOS no longer also dragged the strip where
    the tabs are; a window that got the press is moved by macOS itself (`performWindowDragWithEvent:`), never frame by
    frame by Tern. Test: `the_only_tab_of_a_window_moves_it` (moves by exactly the pointer's path; a wobble is no move);
    live on a real pointer before a release.
222. **Windows that cross never move together or swap** (the owner, 0.14.0: two project windows dragged across each
    other: the grabbed one jumped, sometimes both moved). One drag at a time (`ui::drag`, an explicit state machine);
    the pointer and its button are the desktop's (`ui::desk`), never another window's events; the bar under the pointer
    is the front-most window's by the OS' order, the carried window skipped; a carried window stays a window until it
    is let go (no live swapping). Test: `the_only_tab_of_a_window_moves_it` (crossing, covered bar), with the
    harness's invariants after every step of every drag test (one window per piece, none left empty, nothing lost,
    only the dragged window moves, the line in the front window under the pointer).
223. **Every place is the desktop's** (0.14.1): window frames, displays, the pointer and window moves are asked in
    `ui/desk.rs` only (a fake desktop in tests). Test: `places_are_asked_of_the_desktop_only`.
224. **Closing a project closes its files as their tabs would, and never drops work going on** (found in 0.14.1: a
    project tab's ✕ and "Close project" left an unsaved file unsaved, and closed a working Claude session, a console
    with changes not committed or a running task without a word). One `project_close` for the ✕, the menu, a project
    window's red button and This Window; work going on is asked about (Close Project / Cancel), never dropped
    silently. Tests:
    `closing_a_project_saves_its_files_and_never_drops_work`, `this_tab_replaces_and_new_tab_adds` (0.18.1: item 279).
225. **The model chip never flips at a turn's end** (the manager, 0.14.0: Opus during a turn, Sonnet after it). Which
    model answered comes from the session's start (init) and its main replies' `model` only, never from a result's
    `modelUsage`, which lists every model the turn used (subagents, web search, titles) and serves only per-model
    context windows and costs. One helper shows it everywhere (`Workspace::session_model`: the chip, /model's Current,
    tern_sessions, the team list, Agents). Test: `a_model_click_is_kept_confirmed_and_never_lost` (a result with
    modelUsage {haiku, opus, sonnet} after Opus replies: the chip and /model show Opus),
    `the_chip_says_opus_after_sonnet_then_opus_and_a_cumulative_result` (the owner's steps: Sonnet, then /model opus,
    then a cumulative {sonnet, opus} result: Opus on the chip, /model and the footer, also reopened).

## Opening projects, sorting tabs, /usage with a token (0.14.2)

226. **Opening a project asks This Tab / New Tab, never a separate window** (the owner, 0.14.1: "New Window" opened a
    separate window). This Tab takes the place of the project the window shows (closed as closing it does: files
    saved, work going on asked about first); New Tab adds a project tab to the same window, attached, as before 0.13.0.
    A separate window is a project tab dragged out, or File → New Window. The choices are one table (`OPEN_IN`) for the
    question, "Remember my choice" and Settings → General → "Open projects in"; a choice an older Tern remembered reads
    as it means now (`core::store::OPEN_IN_OLD`: "replace" → This Tab, "new" → New Tab, "this" → New Tab). Claude, the
    `tern` command and a dropped folder always make a New Tab. Tests: `this_tab_replaces_and_new_tab_adds`,
    `a_remembered_window_choice_becomes_a_tab_choice`, `an_old_open_projects_in_choice_migrates`.
227. **A tab being sorted is seen moving** (the owner, 0.14.1: "nothing shows it is dragged; it seems stuck until I
    release"): once the drag starts the grabbed tab is lifted and follows the pointer along its
    bar, kept inside it, above its neighbours; the others slide aside live; let go, it settles into its place. One
    drawing path for every bar (`Workspace::bar_tab`, `ui/tablift.rs`): project, file, session, terminal, database and
    page tabs, the rail, a window of its own; the drag state holds the pointer (`InBar { p }`), and every move that
    changes where the tab is drawn redraws; tear-off, joining another bar, Esc and the only tab moving its window are
    unchanged. Tests: `a_sorted_file_tab_is_seen_moving`, `a_sorted_session_tab_is_seen_moving`,
    `a_sorted_terminal_tab_is_seen_moving`, `a_dragged_rail_button_is_seen_moving`, `the_drag_table`,
    `a_lifted_tab_stays_in_its_bar`.
228. **/usage shows the plan limits with a token from `claude setup-token`** (the owner, 0.14.1: "/usage shows
    nothing"). Claude Code's get_usage has no limits for such a token (`rate_limits` null, also after messages); they
    come with each answer (the stream's `rate_limit_event`), which Tern keeps per account (`chat.rates`, keyed by
    `acct_id`: two accounts never show each other's, the "NN%" chip too) and /usage shows when get_usage has none.
    Before the first answer it says so in one line; an API key says it has no plan limits and shows the session's
    cost; a window not started shows no reset (it said "resets in now"). One function decides (`core::usage::shown`),
    tested with Claude Code's recorded answers (tests/claude-cli/get_usage*.json, rate_limit_event.json). Tests:
    `a_token_shows_the_limits_its_answers_brought`, `an_api_key_says_it_has_no_plan_limits`,
    `a_claude_ai_sign_in_shows_its_plan_and_windows`,
    `usage_shows_the_plan_limits_for_a_token_an_api_key_and_a_sign_in`.

## Tern 0.15.0

229. **One window's choices never wipe another's** (0.14.x: two network tests failed under load unless each ran in a
    process of its own). The lists of each project folder's network and Claude account (`core::netvia`,
    `core::accounts`: what Claude, terminals, debuggers and pages started in a folder read) were one per process, and
    every window replaced the whole list when it opened or changed. Now each window tells its own part
    (`core::told::Told`, the window's `Teller`; This Mac's engine is one teller too) and its part goes with it; a folder
    is in the longest root that holds it, a root two windows tell is the last one's, and a project with no machine is
    told as "this computer" (a project inside another with its own "This computer" no longer took the outer one's
    machine). The same for the accounts of other machines' projects and the keep-my-key choices. A test whose
    project's choices are read by folder uses a folder of its own (`uitests::own_folder`). Tests:
    `each_window_tells_only_its_own_part`, `a_projects_network_goes_through_a_machine_from_its_tab`,
    `the_network_default_a_projects_own_choice_and_for_now`, `a_project_uses_its_own_claude_key_and_it_cannot_be_removed_while_used`
    (run together in one process, with threads).
230. **A failed answer is never asked again at every frame** (found in 0.15.0 with the screen tour): an automation's
    folder on its page was asked of its machine again at every frame while the answer failed (the page hung). A failed
    answer is kept like a good one (as nothing to show) and asked again 3 s later, as a good one is; the same for the
    debugger's variables (a failed "vars" was asked again at every frame, with a message each time).
231. **One chat engine, and nothing of the CLI engine left behind** (owner, 0.15.0): the CLI engine, its "Stream / CLI"
    chip, its screen, its settings and its helper are gone; a state whose sessions ran it opens with every session and
    conversation kept and writes none of the old fields back; a command only Claude Code's interactive CLI has is not in
    the / menu (also when Claude Code lists it) and, typed, says "Run `claude` in a terminal for this one." without
    sending anything to Claude. Tests: `a_state_with_cli_engine_sessions_still_opens`,
    `a_cli_only_command_says_to_run_claude_in_a_terminal`, `chips_and_split_buttons_work`.
232. **A terminal never freezes Tern** (the owner, 0.14.2: `pip install torch` in a Tern terminal and Tern hung): output
    is read and parsed on each terminal's own thread (local, remote and Run task tabs; typing and pastes go through a
    thread too, so a program that does not read its input never holds the window), the window takes the screen only
    to draw it (first, before the parser's next piece: macOS' lock is not fair) and redraws once a frame at most; a flood
    makes the program wait when the screen is 4 MB behind (flow control), never the window; the scrollback is a setting
    (default 1,000 lines) and a short terminal scrolled far back reads the right lines. Tests:
    `a_flooding_terminal_never_freezes_the_window`, `a_short_terminal_scrolled_far_back_reads_the_right_lines`,
    `the_terminal_selects_across_its_scrollback`, `shell_keys_reach_the_terminal_not_the_ide`.
233. **A token's plan limits are the machine's to keep** (0.14.2 kept them in the window's memory): the machine that runs
    a session keeps its account's last 5-hour and weekly windows in a file (by a fingerprint of the key, never the key),
    so they survive a restart and any device asks it for them (`plan_limits`); an older report never wins and two
    accounts never mix. Test: `plan_limits_are_kept_per_account_and_survive_a_restart`.
234. **Tern never queues the person's work because of load** (owner, 0.15.0): a heavy build waited while memory use was
    above 88 %, and "Parallel builds: Auto" queued them on machines under 16 GB; now Auto (the default) and On always
    run them side by side and only Off queues. Test: `capacitor_and_spring_boot_tasks_match_todays` (core::tasks). Caps are about Tern's own memory only, and a cap
    a person may care about is a setting with a standard default.
235. **A release build is checked on every pull request** (0.14.2: a helper compiled only for tests broke the release
    build, found only by a local release build): `ci.yml`'s `release-build` job runs on pull requests too.
236. **A database engine Tern downloads is checked, whole and never in the way** (0.15.0, DuckDB on first use): DuckDB's
    library comes from DuckDB's release only when a DuckDB connection is first used, on the machine that opens the file,
    checked against the SHA-256 pinned in Tern, unpacked beside its place and moved in only when complete (a wrong or
    cut download leaves nothing); the connection shows each step and a failure is said once. Oracle's client goes the
    same way. Tests: `duckdbs_download_is_checked_and_installed_whole`, `a_setup_runs_once_says_its_steps_and_then_is_ready`,
    `a_failed_setup_is_said_once_then_tried_again`, `a_duckdb_connection_shows_its_engine_being_set_up`.
237. **DuckDB's SQL is judged in its own words** (0.15.0): COPY … TO and EXPORT DATABASE change things; ATTACH, INSTALL,
    LOAD and IMPORT change the schema; `EXPLAIN (FORMAT JSON, ANALYZE) DELETE …` (any database) runs the statement and is
    a change, not a read; a row cap survives a trailing `-- comment`. Tests: `duckdb_statements_are_judged_in_its_own_words`,
    `duckdb_run_read_files_page_count` (with the real library when `TERN_DUCKDB_LIB` is set).
238. **A huge folder git does not track never slows Tern** (0.15.0, the owner's ~/ai-lab: a `.venv` of 25,665 files, no
    .gitignore). Tern asked `git status -uall` (25,668 entries instead of 3), on the window's thread at every switch and
    save, and the tree copied the map and went through all of it at every frame. Now git is asked with `-unormal` (a
    folder of new files is one entry; the tree shows its files as new by itself), in the background, at most Settings →
    Editor "Git status limit" (10,000) kept, the map shared and never copied while drawing; Commit, Review and a task's
    changed files expand new folders bounded (dependency folders, by name, stay one row). Never relies on .gitignore.
    Tests: `a_huge_untracked_folder_opens_and_switches_as_fast_as_a_normal_project`,
    `untracked_folders_are_one_entry_and_their_files_still_show_as_new`, `expanding_new_folders_is_bounded_and_skips_dependencies`,
    `the_status_limit_keeps_that_many_and_says_there_were_more`.
239. **A storm of file changes reads git a bounded number of times** (0.15.0): writing 10,000 files into a `.venv` or a
    folder git already shows as new reads git's status no more; elsewhere at most once a second, and for the project
    that changed (a change in another window's project read the shown one's). Test:
    `writing_ten_thousand_files_reads_git_a_bounded_number_of_times`.
240. **Review never runs a program per new file** (0.15.0): `git diff --no-index` ran once per untracked file (25,000
    with a .venv), on the window's thread. The new files' diffs are made in Tern, bounded like Commit. Test:
    `a_new_files_patch_is_what_git_writes`.
241. **Search finds every file at once, with nothing heavy kept** (0.15.0): the file list is read in the background at low
    priority when a project is shown (not at the first search; hidden projects are not read); while it is first read a
    search reads the folder directly ("Indexing…" still finds a file in folders never opened); past 200,000 files /
    16 MB of names (was 1,000,000 / 96 MB, about half of Tern's 200 MB) the list is not kept whole and each search reads
    the folder (complete). Dependency folders stay out by name, without .gitignore (#91, #123 still hold). Tests:
    `search_finds_files_while_the_list_is_read_and_past_its_limit`, `the_file_lists_entries_are_small_and_its_limits_keep_it_bounded`.
242. **Drawing never copies a growing list** (0.15.0): the window copied the whole shown project (every session's
    messages, team, inbox) at every frame, the tree copied git's map and Claude's touched files, Review sorted and joined
    every change. Now the rows take what they draw; Claude's touched files keep the last 1,000.
243. **A closed or hidden project costs nothing** (0.15.0): a closed project's language helpers kept running until Tern
    quit; every folder ever opened in any project's tree stayed in memory; the chat's commands and skills folders were
    read while drawing. Now a closed project's helpers stop at once, the tree keeps only the shown projects' folders (read
    again when shown), and the / commands are read in the background.
244. **A bar's end buttons are never pushed out** (the owner, 0.14.2: with many tabs the "+" went out of the window).
    Every tab bar is one container (`Workspace::tab_bar`): its tabs in a strip that takes the room the bar has, its
    end buttons ("+", ⎇, the globe) after it, pinned. A tab is its title's width up to 240, shrinks to 80 when the bar
    is full (title cut with "…"), then the strip scrolls
    sideways; the tab shown is scrolled into view when it changes (never while a tab of that bar is sorted). One size
    rule for every row of tabs, in `Workspace::bar_tab`. Tests: `the_plus_stays_with_40_project_tabs`, `…_session_tabs`,
    `…_terminal_tabs`, `…_database_tabs`, `…_page_tabs`, `the_bar_scrolls_with_40_file_tabs`,
    `the_bar_scrolls_with_40_tabs_in_a_window_of_its_own` (900 points wide).
245. **A cut-off title is seen whole, also by touch**: every tab's tooltip says its full title (a file: its path in the
    project; a project: its name and where it is; a page: title and address), on every tab; a press held half a second
    without moving shows the same tooltip under the tab (a finger has no hover), gone
    1.5 s after the press ends; a short press shows nothing. Tests: `a_project_tabs_full_title_shows`,
    `a_file_tabs_full_title_shows`, `a_session_tabs_full_title_shows`, `a_terminal_tabs_full_title_shows`,
    `a_database_tabs_full_title_shows`, `a_page_tabs_full_title_shows`, `a_window_tabs_full_title_shows`.
246. **Every editor group's tabs are a bar like every other** (the owner, 0.14.x: the second group's tabs were never
    draggable). Groups are bars by place ("file", "file@1", "file@2"; `wins::file_bar`), drawn and dragged by the same
    path: sorted in either group (lifted), moved to another group (shown there, with the keyboard), torn off, joined
    from a window back into any group; a group a drag empties stays until the drag ends, then closes. Every check of
    "is this file open" counts every group (`core::editx::open_files`), not only the group with the keyboard. Tests:
    `split_editor_tabs_follow_the_drag_rules`, `a_tab_is_put_in_any_group`.
247. **Sorting in a scrolled bar stays in the part of the bar that is seen**, for every bar (a harness row each, beside
    the unit test `a_scrolled_bar_is_where_it_is_seen`): the lifted tab under the pointer inside the visible bar, kept at
    its visible start (never at the scrolled canvas' start), the order live, nothing torn off. Tests:
    `sorting_in_a_scrolled_project_bar_stays_in_view`, `…_file_bar_…`, `…_session_bar_…`, `…_terminal_bar_…`,
    `…_database_bar_…`, `…_page_bar_…`, `…_window_bar_…`.
248. **"Trust this folder" says trusted only when Claude Code will not ask again** (the owner, 0.15.1: "Folder trusted",
    and Claude Code still asked, in a terminal too). A trusted folder above (home) is not this folder's trust: only the
    entry Claude Code reads counts (the repository's top folder, a worktree's main checkout, else the folder itself), and
    Claude Code is stopped only after it saved it. Its question has two wordings ("No, exit" / "No, continue without its
    permissions"; "this folder" / "this repository"). Tests: `a_trusted_folder_above_is_not_this_folders_trust`,
    `trusted_only_once_claude_code_saved_it`; with the real one: `TERN_LIVE=<claude> cargo test live_a_folder_below -- --ignored`.
249. **A signed-out Claude Code shows "Sign in", never "Claude Code is ready"** (found in 0.15.2's first-run check):
    `claude auth status` answers and ends with code 1 when signed out. A fake `claude` in a test ends with the real
    one's exit codes. Not for a project that runs with a key or token. Tests: `health_of_a_claude_code`,
    `without_claude_code_the_chat_says_what_to_do`, `tern_notices_each_step_of_setting_up_claude_code`.
250. **Agents: nothing needs a button press to get out of the way** (the owner, 0.16.0: finished rows piled up under "To
    review" until each was approved). Finished work goes to its project's Completed by itself, a subagent's row goes when it
    ends (a failed one after 30 s), an idle worker's after 30 s; what an older Tern stored never asks. The button's number is
    what needs the person, and equals Needs you. Tests: `agents_now_is_a_tree_and_ended_work_leaves_by_itself`,
    `a_finished_chat_is_completed_and_a_failed_one_needs_you`, `agents_runs_is_one_list_over_every_project`.
251. **Clear never loses work** (0.16.0): it removes rows only. A row with a worktree that is not merged says so, Clear says
    that the worktree stays, and a row that is the only way to such work is kept. Tests:
    `clear_never_loses_work_that_is_not_merged`, `review_v2_a_finished_run_has_a_row_with_its_actions`,
    `now_clear_clears_for_every_device`.
252. **A finished turn's work is taken when it ends** (CI after 0.16.0; the bug is older): a run that reached its budget as its
    turn ended had its session ended before its row was made; the row had no files, so nothing was checked or reviewed.
    A turn's answer, files and commands are captured with its end, never read later from a session that may be gone or
    in its next turn; a step reads the cost before the session's state;
    Stop, a restart or a limit waits until an ended turn is recorded. Tests:
    `a_turn_that_ends_while_its_budget_is_looked_at_keeps_its_files`, `recheck_v2_go_on_reviews_the_work_done_before_the_budget`.
253. **A debug start that fails always says why** (CI, 0.16.1): the debugger's "terminated" (its answer to being told to end)
    could be handled before the failure was written, and the session read "ended" with no reason. The reason is written
    first; only the user's Stop, or a program that ran, stays "ended". Test: `a_failed_start_says_why_when_the_debugger_ends_too`.
254. **A web page is hidden only while something is really drawn over it** (the owner, 0.15.2: every page said "The page is
    hidden while a card or popup is open" with nothing open, until Tern was quit). A bookmark's or a database connection's
    form closed with Esc or a click beside it was still counted as open. What hides a page is what the frame draws
    (`layers`), never a list of flags; a form goes with its popup; Esc closes every menu and card, wherever the keyboard
    is. Test: `a_page_is_hidden_only_while_something_is_drawn_over_it`.
255. **The chat starts as the person's settings say, like the standard clients** (0.17.0): `defaultMode` never applied, as
    Tern always sent its own mode. The order: Tern's setting, the last picked, the person's Claude Code settings on the
    machine that runs it, Claude Code's default; never a project's; model and effort only when chosen; a
    member of a server never gets Skip permissions from the owner's settings. The rule for every engine: a flag only for a
    person's choice. Tests: `a_new_session_starts_in_the_persons_mode`, `the_start_mode_of_the_persons_settings`,
    `the_start_mode_has_an_order`.
256. **A machine's old Claude Code is seen and updated from Tern** (the owner: a remote project had no new models): the
    button shows only when it is behind, runs the machine's own update, never by itself; no network or an older Tern there
    shows nothing. Test: `claude_code_is_updated_from_the_chat_and_settings`.
257. **At most one view of the left rail is on** (0.17.1, the owner: the previous menu stayed active behind the new one):
    Project files, Review, Agents, Docker, Web and Databases are one group. The tree was a flag of its own that no view
    switched off: it stayed lit behind every view and came back when that view was hidden. Now each frame switches it off
    when another view is shown (`rail_one_view`), whatever way it came; each window has its own. A new view goes through
    `toggle_view`. Tests: `the_rails_views_are_one_group`, `the_rails_views_follow_every_other_way_too`,
    `each_window_has_its_own_rail`. Hiding the tree or switching project never leaves the keyboard nowhere (the next key
    was lost): `the_tab_keys_follow_the_view_and_the_project_keys_step_through_projects`.
258. **Ending a session stops only the task it was doing** (0.17.1, found by CI): the task was looked up a moment after
    the session ended, so a Go on (or any message) sent right then was recorded as stopped and its finished work was never
    reviewed. What an action ends is read when it is asked, not later. Test: `going_on_at_once_never_stops_the_new_task`.
259. **A path opens the same way wherever it is clicked** (0.18.0, the owner: "opening links and files is a mess"): a
    relative Markdown link went to the browser, `~/x` became `/x`, a path of a repository inside the project was "not
    found", a path with spaces was no link. The chat, terminals, files and previews all go through `open_target`
    (`ui/opener.rs`), resolved where the project is (`core/opener.rs`); no place opens a path or a web link by itself
    (`cx.open_url` is only for Tern's own fixed pages and sign-ins). A shell's folder is said as the project's own path
    does, and so is every path opened (`in_roots`: a project opened through a link never shows a file twice). The session's or terminal's own folder comes first: a worktree session
    opens its own copy, never the main one (also when the file is found by how its path ends). Tests: `uitests_open`, `core::opener`.
260. **Texts draw with Tern's own colours** (0.18.0, found before the release): links in the chat had become plain text
    colour and a table's header almost black on black, because the UI library copies its colours before Tern sets them.
    After changing a theme colour, `ctheme::apply` ends with `sync_base`. Look at a real picture (dark and light, the
    screen tour) of every new screen. Test: `a_previews_front_matter_and_tables_read_well`.
261. **What only tells something never hides a page** (0.18.0, found in review): the full path shown over a link counted as
    a popup, and the open web page went away. Small signs are added in `layers` after `layers_cover` is set. They go when
    the pointer leaves or the window goes to the back. Test: `the_pointer_over_a_link_says_the_files_full_path`.
262. **A spinner, a cursor or a terminal's line never draws the window again** (0.18.1, the owner: with one running task
    Tern used 167% CPU and typing lagged). Every step of a spinner built the whole window: files, editor, terminal, chat,
    and copied the project's conversations. Now a spinner turns on the graphics card (`kit::spin`), and the window is in
    parts (`ui/parts.rs`) that keep their drawing until their own data changes: what happens often
    says which part changed (`redraw(PARTS, cx)`), never `cx.notify()` on the Workspace. Tests: `uitests_parts` (they count
    builds, not time).
263. **A part of the window is never left behind** (0.18.1): what keeps its drawing must hear of every change (theme, zoom,
    git, problems, files, another project, a machine, windows of their own). Every UI test draws each frame twice, from
    what is kept and afresh, and fails when they differ (`checked_frame`). Something that is not a view (`DiffState`, a
    list's state) needs an observer that redraws its part. What the pointer lit goes dark when it leaves, also a row that
    scrolled under a still pointer, and when only the wheel says that the pointer is elsewhere. Tests:
    `a_row_goes_dark_when_the_pointer_leaves`, `a_popup_keeps_clicks_and_scrolling_away_from_what_is_behind`.
264. **A loop that watches something runs once** (0.18.1): the memory reader started another of itself at every reading,
    hundreds of `vm_stat` a second after a minute of any task, and Tern stayed slow for many seconds after the task was
    closed, until they had all ended. A repeating reader is one loop with a flag. Test: `the_memory_is_read_by_one_reader`.
265. **Only what changed is written to disk** (0.18.1; 2 GB in 4 minutes while sessions worked): each piece of Claude's
    answer, and each letter typed to Claude, marked everything as changed, and every second all conversations were copied
    and written again. Conversations are rows of `state.chats.db` and only the changed ones are written; `state.json` holds
    the rest and is written only when it differs. An older Tern's state is taken over at the first start. Tests:
    `core::chatstore`, `typing_builds_where_it_is_typed`.
266. **A window no one sees does nothing** (0.18.1): hidden, minimized or fully covered, it draws no frame, however many
    spinners, terminals and answers go on in it (`scripts/measure-redraw.sh`, "window hidden").
267. **Closing a terminal asks when something runs in it** (0.18.1): ✕ killed a dev server without a word. Every way (✕, ⌥
    on ✕, the tab's menu, the actions, ⌘W and the red button of a window of its own) goes through `close_terms`: one
    question that names each tab and its program; Cancel closes none. The terminal's own machine says what runs, off the
    window's thread; no answer is asked about too. Tests: `uitests_termclose`, `core::termbusy`.
268. **Saved conversations are never cut, overwritten or dropped without a word** (0.18.1, review): a read error was
    ignored, so a damaged page cut a conversation short and new messages were written over the rest. A conversation is
    read whole or not at all; a damaged database is kept aside and the person is told; a locked one stays where it is.
    Data moves only when a copy is on the disk itself (synced) first, and what only the database has is saved in a file
    before it goes. Tests in `core::chatstore`: every page damaged in turn, the first move cut off at each step.
    Only the start sets a file aside (`store::open`; the rest reads with `load_quiet`). A session that comes back never
    mixes with the rows it had; a message only a newer Tern knows (`Msg::Newer`) is kept and is no damage; a chat the
    person closed is copied nowhere (`Saved::closed`). `databases.json` that does not read is kept too, never replaced.
269. **Two Terns never write the same files, and an older snapshot never replaces a newer one** (0.18.1, review): the lock
    on `state.lock` is held while Tern runs, a second Tern with the same number takes the next free one; saves are
    numbered (`save_at`). One that is quitting says so in `state.lock`, and one started then waits for it (before, after
    3 seconds it opened as window 2, without the projects). State files are mode 600. Tests: `core::instance`, `core::chatstore`.
270. **A long conversation is drawn only when it changes** (0.18.1, review): GPUI builds what is inside a cached view again
    with it, caches in there included. With Claude's panel a cached part, the conversation's own cache did nothing, and
    each letter to Claude, a cursor's blink, a word in the chat beside and a running time built every row on screen. A
    first fix opened and closed the panel's cache by a timer and nudged its opacity to have it drawn: home-made, and it
    built the panel twice for each word. Now the session tabs, each conversation, its search, its message box and what
    covers it lie side by side, each kept until its own data changes, no cache inside another (CLAUDE.md, `ui/parts.rs`).
    A word goes to the text's own view outside drawing and is drawn once. The pointer that goes to the chat beside, a
    conversation in a window of its own that comes back: never behind. A test that guards speed is never dropped with
    the code it guards. Tests: `only_the_conversation_that_changed_is_drawn`, `typing_builds_where_it_is_typed`,
    `the_pointer_in_another_chat_draws_the_two_conversations`, `a_conversation_is_never_behind_in_any_window`,
    `a_search_reads_each_message_once`, `a_conversation_is_not_redrawn_when_something_else_changes`,
    `a_chat_screen_keeps_scrolling_away_from_the_conversation`.
271. **Who changes something tells the part that draws it** (0.18.1, review): "Later" on the bar over the editor, a click
    that closes the debugger's list, a picture of a preview that changed on disk, a file made after its tab, told another
    part or none, and stayed old until something else drew the window. `redraw(PARTS, cx)` names where the state is
    *drawn*, not where the click was. A shared helper (`close_menus`, `debug_close_popups`) tells its parts itself. The
    test asks whether that part was told by the change itself (`uitests_parts::told`): git's next reading or a press
    draws the window too, and hides the mistake. Insert Live Template's arrow keys moved the choice
    without drawing it (`uitests_lists::the_popups_build_only_the_rows_in_view`).
272. **A list that can grow builds only the rows in view** (0.18.1, measured): Review built a row for each of 3,000 changed
    files at every frame (a click took 87 ms, opening it 193 ms). Commit's files, databases and their tables, problems,
    the structure popup, calls, variables and the pick popups did the same. All use `kit::long_column` now; it also goes
    to its real last row at once and stays where it was when rows come or go
    (`a_long_list_builds_only_the_rows_in_view`). Review's first opening still took 115 ms: it asked git again for the
    status the tree has, and began a frame late. It reads from the click on, with that status where it is certain
    (`review_reads_the_same_changes_with_the_status_the_tree_has`; not certain also where the folder itself is one new
    entry of the repository around it, as a session's worktree inside the project: its new files were missing).
    Every other list that grows with what a person has does the same since the second review (a subagent's
    conversation, Resume, templates, folders, saved pages, Docker, the debugger, a server's activity). The row the arrow
    keys choose comes into view, a list that shrinks stays at the nearest row, one that was empty opens at its first row
    when it fills (not its last), a log can be scrolled up while it grows, and a popup with a long list stays inside the
    window ("Move to…" ran off its top while this was being built). Tests: `uitests_lists`.
    Third review: "Needs you" was one row with every card in it, a new tab's saved pages and Settings → Snippets still
    built all of them. A value typed or pasted into a card that is scrolled away arrives (a row's text fields are told
    to the list: `typed_in`). After a scroll by hand a change of the list leaves the place alone, until a key is used
    again: the toolkit does not count the wheel as input. A test that says "the last row is reached" must be able to
    fail (one compared a count with `>= 0`).
273. **A part that is as high as its content is measured again when that settles late** (0.18.1, review): a panel edge
    dragged, or the window made narrower, with a long draft in the message box: the box stayed cut off or too tall until
    the next letter, because the field wraps its text only while it is laid out. A new width is measured in two frames,
    and a kept drawing that is not as high as its box is drawn again (`ui/parts.rs`: `part_high`, `measure`;
    `a_long_message_fits_its_box_when_the_panel_gets_narrower`). The tests' comparison from scratch measures the heights
    afresh too: it used the kept one and could never see this.
274. **Tern writes nothing into another product's folder** (0.18.1, reported by the owner): Add Task… and Add
    Configuration… wrote `.vscode/tasks.json` and `.vscode/launch.json`. A project's tasks, debug configurations and
    snippets live in its `.tern/` folder now; what a project already has in the other place is only read, and still
    listed and run. Tests: `run_and_debug_write_only_into_the_projects_tern_folder`,
    `tasks_are_saved_to_terns_own_folder_only`, `add_configuration_keeps_the_users_comments`.
    The rule is checked in the code too: `fsx::write_own` is the only way Tern writes into a project
    (`tern_writes_into_a_project_only_in_its_own_folder`).
275. **A `${name}` Tern does not know is never an empty word** (0.18.1, review): the new `.tern/tasks.json` knew only
    `${projectFolder}`, so `rm -rf ${workspaceFolder}/dist`, a name the last version's manual taught, ran as
    `rm -rf /dist`. The old names work everywhere; a task, a debug configuration or the task before one with a name
    nobody knows is not run, and says which. The shell's own (`${HOME}`, one set in the command or in `env`, one with a
    default) stay. Tests: `core::taskvars`, `a_variable_nobody_knows_stops_the_configuration`.
276. **A tasks file that does not read runs nothing in its place** (0.18.1, review): with a broken `.tern/tasks.json` the
    other editor's task, or a package script, of the same name ran silently, also as preLaunchTask. Numbers and
    true / false in a task's or configuration's `env` were dropped, and a renamed task was listed twice. Tests:
    `core::projtasks`.
277. **Pictures of pages never reach git** (0.18.1, review): `.tern/screenshots/` was left out of git only where the
    project is a repository's own folder on this device, not in a worktree, a folder inside a repository or on another
    machine, and `.tern/` is shared in git now. A private folder there brings its own `.gitignore`
    (`fsx::own_private`), before the first file. Tests: `core::fsx::own_files_tests`.
278. **What is said about something in a popup is said in that popup** (0.18.1, found by its test): Undo of a deleted
    task stood in the bar at the window's bottom, behind Run: a tap on it closed Run instead
    (`run_and_debug_write_only_into_the_projects_tern_folder`).
279. **A closed project leaves nothing of this window running, and stops nothing that runs elsewhere** (0.18.1, found
    while its terminals got their question): its shells and the programs in them, idle Claude processes, a debug session
    and its web pages went on with no way to reach them; only the first reason was named, a window with two busy projects
    asked about one, an unsaved file in the other half of a split editor was lost, and changes not committed were dropped
    unasked when another project was shown. What this window runs ends with the project (`ui/projclose.rs`), after one
    question that names all of it (queued tasks, and changes made in a table's tab, too); what began while it stood is asked about before anything stops;
    Cancel changes nothing, also of the window. Sessions of the background engine, and everything of a project on another
    machine (a working Claude and a Run task too: 0.18.0 stopped them), are never named and never stopped, and are there when the
    project is opened again. Whatever a window can run for a project is added to `project_at_work` and `project_ends` in
    the same change. Tests: `uitests_projclose`, `closing_a_project_saves_the_files_of_every_editor_group`,
    `closing_the_project_asks_about_its_debug_session_and_ends_it`.
280. **Tern never judges a shell's text** (0.18.1, review: telling by reading a command whether `${out}` has a value let
    `echo web | read out; rm -rf ${out}/x` through and refused `. ./env.sh; echo ${out}`). A `${name}` is told apart by its
    name alone: those of an editor's fixed list are put in or stop the task, in any quotes; every other one goes to the shell
    as it is written. A command that may set `file` or `cwd` itself and uses `${file}` or `${cwd}` stops and says to write
    `$cwd`: working out whose it is deleted `<project>/dist` for `f() { local cwd=$1; rm -rf ${cwd}/dist; }; f web`. Tests: `core::taskvars` (put in with a real shell), `core::projtasks` (sh, bash and zsh).
281. **The name asked for is looked for first, a renamed one's old name after it** (0.18.1, review: a task that `replaces`
    "build" was run although one named "build" was there). And a broken `.tern/debug.json` never starts another file's
    configuration of the same name: it is said. Tests: `core::projtasks`, `core::dap_adapters`.
282. **The cards above the message box are built as they come into view** (0.18.1, review: every open value, sign-in and
    approval card was built each time that part was drawn). They scroll together, each can be reached, and a field being
    typed in stays. Test: `the_cards_above_the_message_box_are_built_as_they_come_into_view`.
283. **Text that is not saved is never dropped without a word** (0.18.1, review; 0.18.0 too): a save that failed (a full
    disk) was ignored by closing a tab, Close Other Tabs, a project or a window, by quitting and by an update, and had
    emptied the file; a file another machine could not write was gone when its tab was closed; a save waiting for a machine
    that is away was in no question once its project was closed; Auto-save off lost everything at quit; the last seconds of
    an SQL console were lost with its project. Every way to close a file asks `Workspace::file_saved` first and stops on its
    answer; nothing else calls `editors.close` for a file with edits. Tests: `uitests_projclose`
    (`a_file_that_cannot_be_saved_never_closes`, `a_save_that_waits_for_its_machine_is_named`,
    `a_closed_projects_console_text_is_kept_and_its_tables_changes_end`), `a_save_that_fails_leaves_the_file_as_it_was`.
284. **A page goes the way its project says now, and no other** (0.18.1): with projects on this device, no web page opened at
    all: WebKit keeps a proxy on the data store, and every page shared one, so after one page through a machine all pages of
    all projects went through it until Tern quit (with two machines, the last one's). This device's
    store never gets a proxy; each machine's pages have a store of their own (`webpanel::store_of`), and nothing loads
    before the store's proxy is checked. The way is asked from the project each time (`web_route`), never kept with the
    tab. A machine that is off is said in the page's place, never a blank page or another network. The same for whatever
    else outlives its setting: a changed database connection is opened again, "this device for now" ends when a network is
    chosen, a Chrome through a machine keeps its proxy's port. And the project's tab names that machine (it said "via this
    device": the name was asked with a path that names no machine; `net_label`). Tests: `a_page_goes_its_projects_way_and_an_offline_machine_is_said`,
    `a_machine_has_one_store_and_it_stays`, `a_changed_connection_is_opened_again`, `the_port_of_an_open_chrome`; by hand
    in the real app (a test cannot hold a native page): through a machine, then this device, then another project.
285. **The window draws only what it was told** (0.18.1): the status bar read the list of connected guests while drawing;
    the network's thread changes it before it says so, and a kept part missed Disconnect until the next change (seen in CI).
    What other threads change is copied into the window's own `remote::told()` together with the event (`remote::look`), and
    parts read only that copy: guests, a guest's busy Claude, links and what they can do, waiting saves, files read from
    another machine, Sharing, server roles, a download's progress. Test: `a_mac_asking_to_come_in_is_shown_and_can_be_allowed`.
286. **Claude's web tools mean the project they are asked from** (0.18.1): web_read said "No page is open" while web_pages
    listed two: without a tab id it looked only at the project the person had in front, and web_open opened there too (through
    that project's network). Every answer gives the real reason. Test: `claudes_web_tools_mean_their_own_projects_pages`.
287. **Text not sent is never lost** (0.18.1): quitting, a crash or closing a project dropped what was in the message box. It is
    kept with its chat (`drafts` in the chat database, written at most once a second and alone), comes back with the chat,
    its project or its conversation, never in another chat, and not after it was sent. Tests: `what_was_not_sent_comes_back`,
    `what_was_not_sent_is_kept_with_its_chat`, `a_damaged_database_keeps_what_was_not_sent`.
288. **Copies made for safety have an end** (0.18.1): `state.before-0.18.1.json` kept chats closed later for good. It goes
    after 30 days, only when the chat database opens and reads well. Test: `the_copy_from_before_goes_after_30_days`.
289. **What comes back by itself comes back in its own project** (0.18.1): a save another machine refused, and a file that
    arrived late, became tabs of the project that was shown. Test: `a_refused_save_goes_to_its_own_project`.
290. **An edited database connection is used by every open console, and saving it loses nothing** (0.18.1): an open console ran on
    by the old way or on the old host, and changes not committed were rolled back without a word. Tests:
    `an_open_console_follows_its_connection`, `a_connection_with_changes_waiting_asks_before_it_is_saved`.
291. **A remote project's localhost is its machine's, however the page gets there** (0.18.1): a link, form or redirect to
    `http://localhost` showed this device's while the bar said "Through <machine>". A local project's own localhost needs no
    machine. A link of another app never replaces the page. Tests: `a_page_goes_only_where_it_may`,
    `a_page_goes_its_projects_way_and_an_offline_machine_is_said`; by hand with real pages: links, forms, frames, new tabs.
292. **Only the person connects a machine they disconnected** (0.18.1): a saved file (reload on save) or Claude's web_reload
    brought it back. Test: `a_page_goes_its_projects_way_and_an_offline_machine_is_said`.
293. **A picture has one size that fits both ways** (0.18.1): a very tall picture pasted to Claude ran out of its message over
    the rows below (its height was worked out again from its width after the limit). Every picture in the chat, the message
    box and the picture popup is drawn with `ui/picture.rs`: one box with its own shape inside a largest width and height,
    never cut or stretched. Tests: `a_tall_or_wide_picture_stays_in_its_message`,
    `a_tall_or_wide_picture_fits_the_box_and_an_answer`.
294. **A web page opens another app only when the person says so** (0.18.1): only email and phone links open directly, others ask
    once per click, with Cancel as the default, never over another question. Test: `a_page_asks_before_it_opens_another_app`.
295. **A page that uses two networks says so** (0.18.1): where the system cannot give each page its own network, other sites
    use this device's, and the page's network chip says it. Test: `a_page_with_two_networks_says_so`.
296. **A save that was refused is never lost without a question** (0.18.1): also for a project that is open but not shown, and a text
    that waits for its tab. Tests: `a_refused_save_goes_to_its_own_project`, `a_text_that_waits_for_its_tab_is_saved_too`.
297. **An edited connection lets go of everything that used the old one** (0.18.1): also its open transactions' sessions. Test:
    `an_edited_connection_lets_go_of_its_consoles`.
298. **A locked chat database loses no text that was not sent** (0.18.1): it is kept beside it until the database opens. Test:
    `a_locked_database_keeps_what_was_not_sent`.
299. **A key in the editor does only what the key needs** (0.18.1): the whole file was read for the ▶ marks while drawing, Auto-save
    wrote (and asked git) seven times a second, and the change bars and the file's structure drew the window when they said
    the same as before. Whole-file work goes to the background and its marks move with the text meanwhile; an answer that
    changes nothing draws nothing. Tests: `the_marks_move_with_the_text`, `the_marks_are_right_after_typing`,
    `auto_save_writes_once_for_many_keys_and_never_late`, `bars_and_structure_end_with_the_last_text`.
300. **Nobody waits for a language server that does not read** (0.18.1): the window waited up to 0.6 s for one that was starting. What
    goes to a server is written by a thread of its own, and nothing but `initialize` is sent before it answered that. Test:
    `a_server_that_does_not_read_yet_keeps_nobody_waiting`.
301. **A drawing or preview wider than the chat is made smaller, not cut off** (0.18.1), also in a narrow panel, and a turned
    photo has its sides as it is shown. Tests: `a_wide_drawing_is_never_cut_off`, `a_turned_photo_has_its_sides_as_shown`,
    `a_tall_picture_in_an_answer_has_a_largest_height`.
302. **A picture is never read or decoded while drawing** (0.18.1): its place has its size at once, the rest comes from the
    background. Test: `a_large_picture_has_its_place_before_it_is_read`.
303. **A text that waits for its tab goes with its file** (0.18.1): renamed again it went to the middle name, deleted it made the
    file again. Test: `a_waiting_text_follows_its_file`. The older text kept in `state.json` goes in the
    same step as the save that finds it: `an_older_text_leaves_the_state_file`, `an_older_text_leaves_the_state_file_at_once`.
304. **Text that is not saved never goes without the person's word** (0.18.1): only deleting or replacing a file themselves takes it
    along. Dragged out of the window it stays in its tab, and Claude's trash is refused while it waits. Tests:
    `a_waiting_text_follows_its_file`, `unsaved_text_stays_when_its_file_goes`.
305. **Pictures of a chat are read near view, once, and let go** (0.18.1): over 64 in one answer they were read again without end, and
    none was ever let go. One in view is never let go; a file written again shows its new picture. All kinds of pictures in an
    answer have the largest height. Tests: `an_answer_with_many_pictures_reads_only_those_near`,
    `pictures_out_of_view_are_let_go`, `a_tall_picture_in_an_answer_has_a_largest_height`.
306. **What waits for a language server is limited** (0.18.1): only a file's newest whole text waits, and a server that does not read
    is started again. Test: `a_server_that_stops_reading_is_started_again`.
307. **A key that changes nothing for the ▶ marks reads nothing again** (0.18.1), and a commit during a comparison is seen without a
    drawing. Tests: `an_edit_that_says_the_same_changes_nothing`, `a_key_in_a_plain_line_reads_no_marks_again`,
    `a_commit_during_a_comparison_is_seen`.
308. **An answer of a language server and an edit never wait for each other** (0.18.1): the locks of a server are taken in one order
    (`core/lsp.rs`), none held in the head of an `if let` or `match` while another is taken. Who waits for a server that ended
    hears it at once. Tests: `an_answer_during_an_edit_stops_nobody`, `who_waits_for_a_server_that_ended_hears_it`,
    `who_waits_for_a_stopped_server_behind_a_script_hears_it`.
309. **A picture scrolled to comes by itself, and one that moves moves** (0.18.1): it stayed blank until the next drawing when its
    size was looked at in the same one, and a GIF in an answer stood still. One in a
    sent message or in the box stands still and costs no drawing. Tests: `a_picture_scrolled_to_comes_by_itself` (with one
    drawing: more of them hide it), `a_moving_picture_moves_in_an_answer_only`.
310. **A word after a picture or a diagram is one drawing** (0.18.1), as in a plain text, while Claude writes: the whole message was
    read again for each. Test: `text_after_a_picture_comes_as_it_is_written`.
