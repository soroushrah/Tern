# Regressions: bugs that can come back

Before a release, check each new or changed feature against this list (a UI test or the real app).
Only bugs a new feature can bring back, one short line each. A bug that its own test guards alone is not listed.

## Looks

1. Long names shorten with "…"; they never push a button out of view.
2. A narrow window or panel: nothing cut off, half visible or on top of something else.
3. Every side panel resizes by its edge, and keeps its width.
4. A view's main action is a clear button that is always there.
5. What can be clicked has the pointer cursor; what people copy can be selected.
6. Popups, menus and cards stay inside the window, and in front of web pages and terminals.
7. A web page is hidden only while something is really drawn over it.
8. No card that keeps coming back: status is a quiet badge.
9. A choice shows its name; a list that grows with the person's setup is a dropdown.
10. Every new screen looked at in dark and light, on a real picture.
11. Very tall, wide and turned pictures fit their place, never cut or stretched.

## Speed and memory

12. Nothing slow while drawing: no program, file, Keychain or network.
13. A part of the window is never left behind: what changes tells the part that draws it.
14. Spinners, cursors, output and typing never draw the whole window.
15. A list that can grow builds only the rows in view, by arrow keys and touch too.
16. A failed answer is never asked again at every frame.
17. A loop that watches something runs once, and ends with what it watched.
18. A hidden window, a hidden or closed project costs nothing.
19. A huge folder without a .gitignore, or a storm of file changes, never slows Tern.
20. Nothing grows without an end: text, history, copies, pictures, what waits for a helper.
21. The window never waits: for a machine, a language helper, a terminal, a lock or a disk.
22. Tern never queues or refuses the person's own work because of load.

## Keys, windows and tabs

23. A native view never keeps the keyboard: a click in Tern types there.
24. ⌘A ⌘C ⌘V ⌘X ⌘Z and Tern's own keys work inside a web page.
25. An existing user's keys never change; new actions take only free keys, never one macOS keeps.
26. ⌥ and ⌃ keys that type or edit text keep doing so.
27. Every action is in a menu or a visible button, so it works by touch.
28. A key or menu item acts in the window it came from; one thing is in one window.
29. At most one view of the left rail is on, and its button hides it again.
30. With two displays, one left of or above the main one, windows open and drag where the pointer is.
31. In full screen, a torn-off tab stays over it. (By hand, with a real pointer: tests use a fake desktop.)
32. Dragging in a tab bar sorts, out of it tears off; the grabbed tab is seen moving.
33. Files dragged to Finder arrive, also from another machine. (By hand.)
34. A bar's end buttons stay in view with 40 tabs.

## Nothing is lost

35. Text that is not saved, or not sent, never goes without the person's word: every way to close, quit or update.
36. Closing a project ends what this window runs for it, after one question; work elsewhere goes on.
37. What a person sets up for a folder comes back when it is opened again.
38. A file of ours that does not read is kept aside and said, never written over; writes are whole.
39. An older Tern's state and settings open with everything kept.
40. Two Terns, or two windows, never write over each other's data or choices.
41. An answer made for an older text or question is refused, never applied.
42. A change to a project's file keeps its comments, line ends and unsaved edits.
43. A download never replaces a file, and never writes outside its folder.
44. Clearing or finishing a row never loses work that is not merged.

## Other machines and networks

45. Each feature works the same on a remote project, or says why not; the work runs there, not on the device.
46. An offline, slow or older machine: a plain message, time limits, no hanging.
47. A project's network and account go the chosen way, or stop and say so; never quietly another.
48. A page uses its project's network, with real pages: links, forms, frames, new tabs. (By hand.)
49. localhost is the project's machine; a database on this computer stays on this computer.
50. Only the person connects a machine they disconnected.
51. Work goes on with the window closed, and the device that comes back sees it.
52. Tern finds its programs without the person's shell setup, on a clean Mac and on Linux.

## Safety

53. Passwords, keys and tokens are only in the Keychain (Linux: the secrets file): not in files, errors or commands.
54. Nothing a project's files say runs as a command; an unknown `${name}` stops the task.
55. A read by Claude never changes data or commits; prod waits for a Commit.
56. What Claude can change is Off, Ask or Auto, and an ask is never a silent yes.
57. Nothing installs, downloads or updates a tool without the person's yes (`core/installs.rs`); a download is checked and put in place whole.
58. Tern writes only into a project's `.tern/`, and pictures of pages never reach git.
59. A page opens another app only after a question; a bad certificate asks, never a white page.
60. One person never sees, stops or undoes another's work on a shared server.

## Claude and agents

61. A session starts with its own model, effort and mode; the chip shows what really runs.
62. Trust, permission and sign-in questions show in the chat, and are answered there.
63. A run or test is green only when it did its work; a failure says why.
64. The chat stays where you read, and follows new output at the bottom.
65. Limits and account are those of the machine and key in use, never another account's.
66. A finished turn's files and answer are kept, also when it ended by a budget or Stop.
67. An automation never starts itself, and runs at the person's own time of day.
68. How Claude is started changed: run the live tests with the real Claude. (By hand.)

## Search and files

69. Search finds every file, also gitignored ones; working is never "No results", and a limit is said.
70. Names with spaces, brackets, accents and other scripts open, search and rename right.
71. A path or link opens the same way everywhere, at its line, in the session's own copy.
72. Files changed outside Tern show by themselves, in the tree, tabs and language helpers.

## Language helpers

73. While a helper reads the project, go to and usages say so: never equal names shown as the answer.
74. A project in a subfolder gets its own helper there, with its own packages and environment.
75. Usages cover the whole project, also when its own config limits what a checker reads.
76. The helper someone has stays, and is never written over, until they choose another.
77. A rename, quick fix or file move changes all its files or none, with one Undo.
