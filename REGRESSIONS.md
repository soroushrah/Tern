# Regressions: bugs that can come back

Before a release, check each new or changed feature against this list (a UI test or the real app).
Only bugs a new feature can bring back, one short line each. A bug that its own test guards alone is not listed.

## Looks

1. Long names shorten with "…"; they never push a button out of view, nor do 40 tabs.
2. A narrow window or panel: nothing cut off, half visible or on top of something else.
3. Every side panel resizes by its edge, and keeps its width.
4. What can be clicked has the pointer cursor; what people copy can be selected.
5. Popups, menus and cards stay inside the window, and in front of web pages and terminals.
6. A web page is hidden only while something is really drawn over it.
7. No card that keeps coming back: status is a quiet badge.
8. A choice shows its name; a list that grows with the person's setup is a dropdown.
9. Every new screen looked at in dark and light, on a real picture; tall, wide and turned pictures fit, never cut.

## Speed and memory

10. Nothing slow while drawing: no program, file, Keychain or network.
11. What changes draws the part that shows it, never the whole window (typing, output, spinners), and leaves none behind.
12. A list that can grow builds only the rows in view, by arrow keys and touch too.
13. A failed answer is never asked again at every frame.
14. A loop runs once and ends with what it watched; a hidden window, a hidden or closed project costs nothing.
15. A huge folder without a .gitignore, or a storm of file changes, never slows Tern.
16. Nothing grows without an end: text, history, copies, pictures, a file or a change of any size, what waits for a helper.
17. The window never waits: for a machine, a language helper, a terminal, a lock or a disk.
18. Tern never queues or refuses the person's own work because of load.

## Keys, windows and tabs

19. A click in Tern types there, never in a native view; ⌘A ⌘C ⌘V ⌘X ⌘Z and Tern's own keys work inside a web page.
20. An existing user's keys never change; new actions take only free keys, never one macOS keeps.
21. ⌥ and ⌃ keys that type or edit text keep doing so.
22. Every action is in a menu or a clear button that is always there, so it works by touch.
23. A key or menu item acts in the window it came from; one thing is in one window, and one view of the left rail is on.
24. With two displays, one left of or above the main one, windows open and drag where the pointer is.
25. Dragging in a tab bar sorts, out of it tears off, in view all the way, also over full screen. (By hand.)
26. Files dragged to Finder arrive, also from another machine. (By hand.)

## Nothing is lost

27. Text that is not saved, or not sent, never goes without the person's word: every way to close, quit or update.
28. Closing a project ends what this window runs for it, after one question; work elsewhere goes on.
29. What a person sets up for a folder comes back when it is opened again.
30. A file of ours that does not read is kept aside and said, never written over; writes are whole.
31. An older Tern's state and settings open with everything kept.
32. Two Terns, or two windows, never write over each other's data or choices.
33. An answer made for an older text or question is refused, never applied.
34. A change to a project's file keeps its comments, line ends and unsaved edits.
35. A download is checked and put in place whole; it never replaces a file, and never writes outside its folder.
36. Clearing or finishing a row never loses work that is not merged.

## Other machines and networks

37. Each feature works the same on a remote project, or says why not; the work runs there, not on the device.
38. An offline, slow or older machine: a plain message, time limits, no hanging.
39. A project's network, account and pages (links, forms, frames, new tabs) go the chosen way, or stop and say so; never another.
40. localhost is the project's machine; a database on this computer stays on this computer.
41. Only the person connects a machine they disconnected.
42. Work goes on with the window closed, and the device that comes back sees it.
43. Tern finds its programs without the person's shell setup, on a clean Mac and on Linux.

## Safety

44. Passwords, keys and tokens are only in the Keychain (Linux: the secrets file): not in files, errors or commands.
45. Nothing a project's files say runs as a command; an unknown `${name}` stops the task.
46. A read by Claude never changes data or commits; prod waits for a Commit.
47. What Claude can change is Off, Ask or Auto, and an ask is never a silent yes.
48. The general helpers (CSS, HTML, JSON, YAML, Shell, Prettier) come with no question, removed ones stay away, also after the next install; a language's tools, debuggers and database clients are offered, one question at a time; a look for a tool downloads nothing.
49. Tern writes only into a project's `.tern/`, and pictures of pages never reach git.
50. A page opens another app only after a question; a bad certificate asks, never a white page.
51. One person never sees, stops or undoes another's work on a shared server.

## Claude and agents

52. A session starts with its own model, effort, mode and account; the chip and the limits are of what really runs.
53. Trust, permission and sign-in questions show in the chat, and are answered there.
54. A run or test is green only when it did its work; a failure says why.
55. The chat stays where you read, and follows new output at the bottom.
56. A turn's files and answer are kept, also after a budget or Stop; a message that waits is then answered in full.
57. An automation never starts itself, and runs at the person's own time of day.
58. How Claude is started changed: run the live tests with the real Claude. (By hand.)

## Search and files

59. Search finds every file, also gitignored ones; working is never "No results", and a limit is said.
60. Names with spaces, brackets, accents and other scripts open, search and rename right.
61. A path or link opens the same way everywhere, at its line, in the session's own copy; a click that moves a pixel or two opens it, and the window never waits for the browser.
62. Files changed outside Tern show by themselves, in the tree, tabs and language helpers; the cursor and the view stay, and Auto-save never writes over such a change.
63. A dropped file goes where it is let go, also right after typing: the middle opens it, a chat takes it, a terminal types its path.
64. ⌘F searches what is in front (a preview too), or does nothing; never the file behind it.

## Language helpers

65. While a helper starts or reads the project, go to and usages say so, never equal names shown as the answer, and a rename waits: never half of one.
66. A project in a subfolder gets its own helper there, with its own packages and environment. Try helpers and debuggers with the real ones too, not only fakes.
67. The helper someone has stays, and is never written over, until they choose another; an updated one runs at once.
68. A rename, quick fix, extract or file move changes all its files or none, with one Undo, also on another machine and in a file with unsaved text; one that changes nothing says so. A suggestion that is taken back brings no import later.
69. A closed box gives the keyboard back to where it was. ⌘S saves the text you are in: the tab, a database console's query, the file beside Review; ⌘⏎ runs the query in every key set.
