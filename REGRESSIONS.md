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
    /etc/zshrc put the history into Tern's startup folder (`HISTFILE` is set back, as VS Code does), and ZDOTDIR is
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
