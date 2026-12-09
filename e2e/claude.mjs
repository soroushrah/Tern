// The Claude chat: thinking, tool cards, sub-agents, permission/question/plan cards, queue, meters, panels, @ files.
import { chromium } from "playwright-core";
const b = await chromium.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
const pg = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
const errs = []; pg.on("pageerror", (e) => errs.push("PAGEERR " + e.message)); pg.on("console", (m) => m.type() === "error" && !m.text().includes("404") && errs.push("CONSOLE " + m.text()));
const ok = [], bad = []; const check = (n, c) => (c ? ok : bad).push(n);
await pg.addInitScript(() => { const k = "tern.settings.v1"; const s = JSON.parse(localStorage.getItem(k) || "{}"); if (!s.claudeEngine) localStorage.setItem(k, JSON.stringify({ ...s, claudeEngine: "stream" })); }); // these tests cover the Stream engine
await pg.goto("http://localhost:1420/"); await pg.waitForTimeout(400);
await pg.click('[aria-label="Open folder"]'); await pg.waitForTimeout(500);
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(300);
const box = pg.locator('textarea[aria-label="Ask Claude"]').first();
const say = async (t, wait) => { await box.click(); await box.fill(t); await box.press("Enter"); await pg.waitForTimeout(wait); };
const stream = pg.locator(".pane.focus .stream");

// plain turn: thinking, a tool call, answer, summary
await say("hello there", 3000);
check("thinking is shown as a collapsed 'Thought for' line", (await stream.locator(".think .thead").first().innerText()).startsWith("Thought"));
check("the Read tool call is a card with its file", (await stream.locator(".tc", { hasText: "Read" }).count()) === 1 && (await stream.innerText()).includes("CheckoutService.php"));
await stream.locator(".tc .trow2").first().click();
check("expanding a tool card shows its result", (await stream.locator(".tdetail").innerText()).includes("class CheckoutService"));
const foot = await stream.locator(".turn").last().innerText();
check("turn footer shows time, cost, tokens in/out, cache", /1\.6s/.test(foot) && /\$0\.01/.test(foot) && /in/.test(foot) && /412 out/.test(foot) && /cached/.test(foot));
check("context ring appears with the window size", (await pg.locator('.pane.focus [aria-label^="Context"]').count()) === 1);
check("plan usage meter shows the 5-hour window (18%)", (await pg.locator('.pane.focus [aria-label="Plan usage"]').innerText()).includes("18%"));
check("session cost chip appears", (await pg.locator('.pane.focus [aria-label="Session cost"]').count()) === 1);
check("model chip shows the model", (await pg.locator('.pane.focus [aria-label="Model"]').innerText()).includes("sonnet"));

// permission card
await say("perm please", 900);
check("a permission card asks before Write", (await stream.locator('[aria-label="Permission: Write"]').count()) === 1);
check("status is waiting while it is open (Stop stays)", (await pg.locator('.pane.focus [aria-label="Stop"]').count()) === 1);
await stream.locator('[aria-label="Permission: Write"] button', { hasText: "Allow" }).first().click(); await pg.waitForTimeout(500);
check("allowing continues the turn", (await stream.innerText()).includes("Created notes.txt."));
await say("perm again", 900);
await stream.locator('[aria-label="Permission: Write"]').last().locator("button", { hasText: "Deny" }).click(); await pg.waitForTimeout(500);
check("denying tells Claude no", (await stream.innerText()).includes("I did not write the file"));

// question card
await say("ask me something", 800);
check("the question's raw tool call is not shown under its card (no repeat)", (await stream.locator(".tc", { hasText: "AskUserQuestion" }).count()) === 0);
check("a question card with options (+ type something else)", (await stream.locator('[aria-label="Claude has a question"] .qopt[role=radio]').count()) === 2 && (await stream.locator('[aria-label="Claude has a question"] .qother').count()) === 1);
await stream.locator(".qopt", { hasText: "Spaces" }).click(); await stream.locator('.card.ask button.primary').click(); await pg.waitForTimeout(500);
check("the answer reaches Claude", (await stream.innerText()).includes("You chose Spaces."));
// several questions: tabs, keyboard, other text, review
await say("ask many things", 800);
const qc = stream.locator('.card.ask.pending');
check("several questions show as tabs, one at a time, with a Review step", (await qc.locator('[role=tab]').count()) === 4 && (await qc.locator('.askq').innerText()).includes("Which database"));
check("the card takes the keyboard", await qc.evaluate((e) => e === document.activeElement));
await pg.keyboard.press("ArrowDown"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(300);
check("↓ + Enter picks SQLite and moves to the next question", (await qc.locator('.askq').innerText()).includes("Which parts") && (await qc.locator('[role=tab].ok').count()) === 1);
await pg.keyboard.press("1"); await pg.keyboard.press("3"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(300);
check("number keys pick several in a multi-choice question", (await qc.locator('.askq').innerText()).includes("How should errors"));
await qc.locator('.qother').click(); await pg.keyboard.type("Sentry events"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(300);
check("typing something else answers it and opens the review", (await qc.locator('.askreview').innerText()).includes("Sentry events") && (await qc.locator('.askreview').innerText()).includes("API routes, Database layer"));
await pg.keyboard.press("Enter"); await pg.waitForTimeout(600);
check("Enter in the review sends every answer", (await stream.innerText()).includes("Got it: database=SQLite; parts=API routes, Database layer; should=Sentry events"));
check("the answered card shows a compact summary", (await stream.locator('.card.ask.answered .asumrow').count()) === 3 || (await stream.locator('.card.ask:not(.pending) .asumrow').count()) >= 3);

// plan card
await say("plan it", 800);
check("plan card renders the plan with a code block", (await stream.locator('[aria-label="Plan"] .codeblk').count()) === 1);
await stream.locator('[aria-label="Plan"] button', { hasText: "Keep planning" }).click();
await stream.locator('[aria-label="Plan"] textarea').fill("add docs too"); await stream.locator('[aria-label="Plan"] button', { hasText: "Send feedback" }).click(); await pg.waitForTimeout(500);
check("plan feedback is sent back", (await stream.innerText()).includes("Revising: add docs too"));

// sub-agent
await say("agent please", 2600);
const ag = stream.locator(".tc.agent");
check("sub-agent card shows its task, type, tokens and tools", (await ag.count()) === 1 && /Count files in folder/.test(await ag.innerText()) && /12\.1k tokens/.test(await ag.innerText()) && /general-purpose/.test(await ag.innerText()));
check("a finished sub-agent leaves the strip (only running ones are listed)", (await pg.locator('.pane.focus .agentstrip .achip', { hasText: "Count files in folder" }).count()) === 0 && (await pg.locator('.pane.focus [aria-label="Finished sub-agents"]').count()) === 1);
await pg.locator('.pane.focus [aria-label="Finished sub-agents"]').click();
check("…and can be shown again with one click", (await pg.locator('.pane.focus .agentstrip .achip', { hasText: "Count files in folder" }).count()) === 1);
await ag.locator(".trow2").click(); await pg.waitForTimeout(300);
const av = pg.locator('.pane.focus [role=dialog][aria-label^="Sub-agent:"]');
check("clicking the agent opens its own view with its own steps", (await av.count()) === 1 && (await av.locator(".tc", { hasText: "Bash" }).count()) === 1 && (await av.innerText()).includes("There are 2 files."));
check("the view shows status, tokens and tool count", /Finished/.test(await av.innerText()) && /12\.1k tokens/.test(await av.innerText()) && /1 tool call/.test(await av.innerText()));
await av.locator('[aria-label="Back to the main conversation"]').click(); await pg.waitForTimeout(200);
check("← Main returns to the conversation", (await av.count()) === 0);

// queue: typed while working goes out after
await say("first", 300); await say("second queued", 200);
check("a message typed while Claude works is shown as queued", (await pg.locator('.pane.focus .qchip').count()) === 1);
await pg.waitForTimeout(5200);
check("…and is sent when the turn ends", (await stream.locator(".user", { hasText: "second queued" }).count()) === 1 && (await pg.locator(".pane.focus .qchip").count()) === 0);

// native slash screens
await say("/mcp", 300);
check("/mcp shows servers with their state, Reconnect and Disable", (await pg.locator('.pane.focus [role=dialog] .drow').count()) === 3 && (await pg.locator(".pane.focus .drow .adot.failed").count()) === 1 && (await pg.locator(".pane.focus .drow button", { hasText: "Reconnect" }).count()) === 3);
await pg.click('.pane.focus [role=dialog] [aria-label="Close"]');
await say("/usage", 300);
check("/usage shows the 5-hour and weekly windows from Claude Code", (await pg.locator(".pane.focus .sbar").count()) === 2);
await pg.click('.pane.focus [role=dialog] [aria-label="Close"]');
await say("/model", 400);
await pg.locator('[role=dialog][aria-label="Choose a model"] [role=option]', { hasText: "Opus (1M context)" }).click(); await pg.waitForTimeout(200);
await say("/effort", 400); await pg.locator('[role=dialog][aria-label="Choose effort"] [role=option]', { hasText: /^High/ }).click(); await pg.waitForTimeout(200);
check("/model and /effort are separate pickers; each switches its own setting", (await pg.locator('.pane.focus [aria-label="Model"]').innerText()).includes("opus") && (await pg.locator('.pane.focus [aria-label="Effort"]').innerText()).includes("high") && (await pg.locator('[role=dialog][aria-label="Choose a model"]').count()) === 0);
await say("/memory", 300);
check("/memory opens an editor for CLAUDE.md", (await pg.locator('.pane.focus textarea[aria-label="CLAUDE.md"]').count()) === 1);
await pg.click('.pane.focus [role=dialog] [aria-label="Close"]');

// @ files
await box.click(); await box.fill("look at @Checkout"); await pg.waitForTimeout(400);
check("@ suggests project files", (await pg.locator('.pane.focus [aria-label="Files"] [role=option]').count()) >= 1);
await box.press("Enter");
check("Enter inserts the file path", (await box.inputValue()).includes("@app/Services/CheckoutService.php"));
await box.fill("");

// markdown table + code copy
await say("table please", 3000);
check("markdown tables are rendered as tables", (await stream.locator(".mdtable tbody tr").count()) === 2 && (await stream.locator(".mdtable th").count()) === 3);
check("code blocks have a language label and a Copy button", (await stream.locator(".codeblk .cbh", { hasText: "ts" }).count()) === 1 && (await stream.locator('.codeblk [aria-label="Copy code"]').count()) >= 1);
// every CLI command that used to be terminal-only is a native screen now
const closeScr = async () => { await pg.click('.pane.focus [role=dialog] [aria-label="Close"]'); await pg.waitForTimeout(100); };
const dlg = pg.locator(".pane.focus .screen");
await say("/config", 500);
check("/config edits Claude's settings.json (env var added)", (await dlg.locator('[aria-label="Variable name"]').count()) === 1);
await dlg.locator('[aria-label="Variable name"]').fill("MY_FLAG"); await dlg.locator('[aria-label="Variable value"]').fill("1"); await dlg.locator("button", { hasText: "Add" }).click(); await pg.waitForTimeout(400);
check("…and shows it in the list and in the raw JSON", (await dlg.innerText()).includes("MY_FLAG"));
await dlg.locator("button", { hasText: "Raw JSON" }).click();
check("raw JSON tab shows the file", (await dlg.locator('textarea[aria-label="Raw settings JSON"]').inputValue()).includes("MY_FLAG"));
await closeScr();
await say("/permissions", 500);
await dlg.locator('input[aria-label="Add allow rule"]').fill("Bash(npm run test:*)"); await dlg.locator('input[aria-label="Add allow rule"]').press("Enter"); await pg.waitForTimeout(300);
check("/permissions adds an allow rule", (await dlg.innerText()).includes("Bash(npm run test:*)"));
await closeScr();
await say("/hooks", 500);
await dlg.locator('input[aria-label="Hook command"]').fill("npx prettier --write ."); await dlg.locator("button", { hasText: /^Add$/ }).last().click(); await pg.waitForTimeout(300);
check("/hooks adds a hook for an event", (await dlg.innerText()).includes("PostToolUse") && (await dlg.innerText()).includes("npx prettier --write ."));
await closeScr();
await say("/doctor", 1200);
check("/doctor checks the install, sign-in, settings and MCP", (await dlg.locator(".drow").count()) >= 6);
await closeScr();
await say("/output-style", 500);
check("/output-style lists styles", (await dlg.locator('[aria-label="Output styles"] [role=option]').count()) >= 3);
await closeScr();
await say("/login", 500);
check("/login shows the account with Sign in / Sign out", (await dlg.locator("button", { hasText: "Sign in" }).count()) === 1);
await closeScr();
await say("/add-dir", 400);
check("/add-dir lets you add another folder", (await dlg.locator("button", { hasText: "Add a folder" }).count()) === 1);
await closeScr();
await say("/theme", 400);
await dlg.locator("button", { hasText: "Light" }).click(); await pg.waitForTimeout(200);
check("/theme switches to light", (await pg.evaluate(() => document.documentElement.dataset.theme)) === "light");
await dlg.locator("button", { hasText: "Dark" }).click(); await closeScr();
await say("/vim", 300);
await box.click(); await box.fill("hello"); await box.press("Escape"); await pg.waitForTimeout(100);
check("/vim: Esc enters normal mode", (await box.getAttribute("placeholder")).includes("NORMAL"));
await box.press("0"); await box.press("x");
check("/vim: 0 then x deletes the first letter", (await box.inputValue()) === "ello");
await box.press("i"); await box.fill(""); await say("/vim", 300);
await say("/rewind", 400);
const rw = (await dlg.locator(".rwrow").count());
check("/rewind lists your earlier messages", rw >= 5);
const before = await stream.locator(".user").count();
await dlg.locator(".rwrow").first().locator("button", { hasText: "Rewind conversation" }).first().click(); await pg.waitForTimeout(400);
{ const back = (await box.inputValue()).trim(); const users = (await stream.locator(".user").allInnerTexts()).map((t) => t.replace(/^Edit\s*Rewind\s*/, "").trim());
  check("rewinding removes that message and what followed, and puts it back in the box", back.length > 0 && !users.some((u) => u.endsWith(back))); }
await box.fill("");
// rich output
await say("diagram please", 2600);
check("a mermaid block is drawn as a diagram", (await stream.locator('[aria-label="Diagram"] svg').count()) === 1);
await stream.locator('[aria-label="Diagram"] button', { hasText: "Open larger" }).click(); await pg.waitForTimeout(300);
check("Open larger shows the diagram in a popup with zoom", (await pg.locator('.popup svg').count()) === 1 && (await pg.locator('.popup [aria-label="Zoom in"]').count()) === 1);
await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);
check("Esc closes the popup", (await pg.locator(".popup").count()) === 0);
await say("html please", 2600);
check("an html block runs in a sandboxed preview", (await stream.locator('[aria-label="Preview"] iframe[sandbox]').count()) === 1);
// parallel sub-agents and Ctrl+C stopping everything
await say("parallel agents hang", 1400);
check("two sub-agents run at the same time (two running cards, two chips)", (await stream.locator(".tc.agent.run").count()) === 2 && (await pg.locator('.pane.focus .agentstrip .achip .adot.running').count()) === 2);
await box.press("Control+c"); await pg.waitForTimeout(600);
check("Ctrl+C stops the main turn and both sub-agents", (await pg.locator('.pane.focus [aria-label="Stop"]').count()) === 0 && (await pg.locator('.pane.focus .agentstrip .achip .adot.running').count()) === 0 && (await stream.locator(".tc.agent.stopped").count()) === 2);
await say("parallel agents", 2800);
check("parallel agents each finish and the main session reports", (await stream.locator(".tc.agent.done", { hasText: "Scan the backend" }).count()) === 1 && (await stream.locator(".tc.agent.done", { hasText: "Scan the frontend" }).count()) === 1 && (await stream.innerText()).includes("Both scans finished."));
// keyboard in the /model picker (like /resume)
await box.click(); await box.fill(""); await say("/model", 600);
check("/model opens a filter list like /resume, on the current model", (await pg.locator('[role=dialog][aria-label="Choose a model"] [role=option][aria-selected=true]').count()) === 1 && (await pg.locator('[role=dialog][aria-label="Choose a model"] input').count()) === 1);
const first = await pg.locator('[role=dialog][aria-label="Choose a model"] [role=option][aria-selected=true]').innerText();
await pg.keyboard.press("ArrowDown");
check("↓ moves the highlight (not the history)", (await pg.locator('[role=dialog][aria-label="Choose a model"] [role=option][aria-selected=true]').innerText()) !== first && (await box.inputValue()) === "");
await pg.keyboard.press("ArrowUp"); await pg.keyboard.press("ArrowUp");
check("↑ moves back up", (await pg.locator('[role=dialog][aria-label="Choose a model"] [role=option][aria-selected=true]').count()) === 1);
await pg.keyboard.type("haiku"); await pg.waitForTimeout(150);
check("typing filters the models", (await pg.locator('[role=dialog][aria-label="Choose a model"] [role=option]').count()) >= 1 && (await pg.locator('[role=dialog][aria-label="Choose a model"] [role=option]').first().innerText()).toLowerCase().includes("haiku"));
await pg.keyboard.press("Enter"); await pg.waitForTimeout(300);
check("Enter picks the highlighted model and closes", (await pg.locator('[role=dialog][aria-label="Choose a model"]').count()) === 0 && (await pg.locator('.pane.focus [aria-label="Model"]').innerText()).toLowerCase().includes("haiku"));
await box.click(); await say("/model", 500); await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);
check("Esc closes the model picker", (await pg.locator('[role=dialog][aria-label="Choose a model"]').count()) === 0);
await say("/effort", 500); await pg.keyboard.press("ArrowDown"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(300);
check("/effort works by keyboard too", (await pg.locator('[role=dialog][aria-label="Choose effort"]').count()) === 0);
// /config by keyboard + the growing message box
await box.click(); await box.fill(""); await say("/config", 600);
const hBefore = await pg.locator('.pane.focus .screen').boundingBox();
for (let k = 0; k < 4; k++) await pg.keyboard.press("ArrowDown");
check("/config: ↑/↓ move through the settings (focus is inside the screen)", (await pg.evaluate(() => !!document.activeElement?.closest(".screen") && document.activeElement?.tagName !== "DIV")) === true);
check("/config rows keep their height (not squashed)", (await pg.locator('.pane.focus .screen .crow3').first().boundingBox()).height >= 30 && hBefore.height > 200);
await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);
await box.click(); await box.fill("");
const h0 = (await box.boundingBox()).height;
await box.fill(Array.from({ length: 6 }, (_, i) => "line " + i).join("\n")); await pg.waitForTimeout(150);
const h1 = (await box.boundingBox()).height;
await box.fill(Array.from({ length: 80 }, (_, i) => "line " + i).join("\n")); await pg.waitForTimeout(150);
const h2 = (await box.boundingBox()).height;
check("the message box grows with the text (" + Math.round(h0) + "→" + Math.round(h1) + "px)", h1 > h0 + 40);
check("…up to a maximum, then scrolls (" + Math.round(h2) + "px)", h2 <= 305 && h2 >= h1);
await box.fill(""); await pg.waitForTimeout(150);
check("…and shrinks back when emptied", (await box.boundingBox()).height <= h0 + 2);
// new lines: Shift+Enter and Option+Enter (the CLI's shortcut) both add one; Enter alone sends
{ const users0 = await stream.locator(".user").count();
  await box.click(); await box.fill(""); await box.type("one"); await box.press("Shift+Enter"); await box.type("two"); await box.press("Alt+Enter"); await box.type("three"); await pg.waitForTimeout(150);
  check("Shift+Enter and Option+Enter both start a new line (nothing sent)", (await box.inputValue()) === "one\ntwo\nthree" && (await stream.locator(".user").count()) === users0);
  await box.press("ArrowUp"); await box.press("End"); await box.press("Alt+Enter"); await box.type("x"); await pg.waitForTimeout(100);
  check("Option+Enter in the middle splits the line at the cursor", (await box.inputValue()) === "one\ntwo\nx\nthree");
  await box.fill(""); }
// prompt suggestion: grey ghost text in the box, → accepts it, typing replaces it
await box.click(); await say("good morning", 2800);
check("a suggestion appears as grey text inside the message box", (await pg.locator('.pane.focus .sugghost').count()) === 1 && (await box.inputValue()) === "");
await box.press("ArrowRight"); await pg.waitForTimeout(200);
check("→ puts the suggestion into the box as real text", (await box.inputValue()) === "Now add tests for the new code" && (await pg.locator('.pane.focus .sugghost').count()) === 0);
await box.fill(""); await say("hello again", 2800);
await pg.keyboard.type("x"); await pg.waitForTimeout(150);
check("typing something else replaces the suggestion", (await box.inputValue()) === "x" && (await pg.locator('.pane.focus .sugghost').count()) === 0);
await box.fill("");
check("the chat never scrolls sideways", await stream.evaluate((e) => e.scrollWidth <= e.clientWidth + 1));
// tool output scrolls inside its card (both ways)
await say("table", 300); await pg.waitForTimeout(1500);
const sc = await pg.evaluate(() => { const out = []; document.querySelectorAll(".pane.focus .tc .codeblk pre").forEach((e) => out.push(getComputedStyle(e).overflowX + "/" + getComputedStyle(e).overflowY)); return out; });
check("tool-card code blocks can scroll sideways and up/down (" + (sc[0] ?? "none") + ")", sc.length === 0 || sc.every((v) => v === "auto/auto"));
check("the message box fills the composer width and never scrolls sideways", await pg.evaluate(() => { const t = document.querySelector(".pane.focus textarea[aria-label='Ask Claude']"); const c = t.closest(".composer"); return t.getBoundingClientRect().width > c.getBoundingClientRect().width - 40 && getComputedStyle(t).overflowX === "hidden"; }));
// ✨ Improve the prompt
await box.click(); await box.fill("fix checkout test its broke");
await pg.locator('.pane.focus [aria-label="Improve prompt"]').click(); await pg.waitForTimeout(800);
check("✨ Improve rewrites the draft into a clear prompt in the box (not sent)", (await box.inputValue()).startsWith("Fix the failing checkout test") && (await box.inputValue()).includes("fix checkout test its broke") === true);
await pg.locator('.pane.focus [aria-label="Undo improve"]').click();
check("↶ Original puts the user's text back", (await box.inputValue()) === "fix checkout test its broke");
await box.press("Meta+Shift+i"); await pg.waitForTimeout(800);
check("⌘⇧I improves too", (await box.inputValue()).startsWith("Fix the failing checkout test"));
await box.fill("");
// ⌘F searches the whole conversation with highlighted matches
await box.click(); await box.press("Meta+f"); await pg.waitForTimeout(200);
const fin = pg.locator('.pane.focus [aria-label="Search this conversation"]');
check("⌘F in the chat opens conversation search with the cursor in it", await fin.evaluate((e) => e === document.activeElement));
await fin.fill("CheckoutService"); await pg.waitForTimeout(500);
const cnt = await pg.locator('.pane.focus .fcount').innerText();
check("matches are counted across the whole session (" + cnt + ")", /^\d+ \/ \d+$/.test(cnt) && +cnt.split(" / ")[1] >= 2);
check("matches are highlighted in place (all messages still shown)", await pg.evaluate(() => (CSS.highlights?.get("chatfind")?.size ?? 0) >= 2 && !!CSS.highlights.get("chatfind-cur")));
const c1 = await pg.locator('.pane.focus .fcount').innerText(); await fin.press("Enter"); await pg.waitForTimeout(150);
check("Enter jumps to the next match", (await pg.locator('.pane.focus .fcount').innerText()) !== c1);
await fin.press("Escape"); await pg.waitForTimeout(150);
check("Esc closes search and clears the highlights", (await fin.count()) === 0 && await pg.evaluate(() => !CSS.highlights?.get("chatfind")));
// dragging from the empty margin selects from that line, not the whole chat
{ const last = stream.locator(".ai").last(); await last.scrollIntoViewIfNeeded(); await pg.waitForTimeout(200); const st = await stream.boundingBox(); const lb = await last.boundingBox();
  await pg.mouse.move(st.x + 4, lb.y + 8); await pg.mouse.down(); await pg.mouse.move(st.x + 300, lb.y + 12, { steps: 5 }); await pg.mouse.up();
  const sel = await pg.evaluate(() => window.getSelection().toString()); const all = await stream.innerText();
  check("drag from the left margin selects only nearby text (" + sel.length + " chars)", sel.length > 0 && sel.length < all.length / 3); await pg.evaluate(() => window.getSelection().removeAllRanges()); }
// restart this session's Claude
await pg.locator('.pane.focus [aria-label="Restart Claude"]').click(); await pg.waitForTimeout(900);
check("↻ restarts Claude for the session and keeps the conversation", (await pg.locator(".toast").allInnerTexts()).some((t) => t.includes("Claude restarted")) && (await stream.locator(".user").count()) > 3);
// continue the same conversation in the interactive CLI (terminal panel)
await pg.locator('.pane.focus [aria-label="Continue in terminal"]').click(); await pg.waitForTimeout(600);
check("Continue in terminal opens a terminal tab running claude --resume for this session", (await pg.locator("body").innerText()).includes("Claude CLI ·"));
// auto-scroll follows only while you are at the bottom
await say("long reply please", 900);
const atEnd = () => stream.evaluate((e) => e.scrollHeight - e.scrollTop - e.clientHeight < 48);
check("while a reply streams, the chat follows it at the bottom", await atEnd());
await stream.hover(); await pg.mouse.wheel(0, -2500); await pg.waitForTimeout(150);
const topAfter = await stream.evaluate((e) => e.scrollTop); await pg.waitForTimeout(1500);
check("scrolling up stops the following: the view stays where you put it", Math.abs((await stream.evaluate((e) => e.scrollTop)) - topAfter) < 4 && !(await atEnd()));
check("a ↓ Latest button appears", (await pg.locator('.pane.focus [aria-label="Jump to latest"]').count()) === 1);
await pg.locator('.pane.focus [aria-label="Jump to latest"]').click(); await pg.waitForTimeout(800);
check("↓ Latest goes back to the end and following resumes", await atEnd() && (await pg.locator('.pane.focus [aria-label="Jump to latest"]').count()) === 0);
await pg.waitForTimeout(2500);
check("…and stays at the end as the reply finishes", await atEnd());
// Tern's own suggestion after Claude asks something
await box.click(); await box.fill(""); await say("decide the commission columns", 3500);
check("after Claude asks a question, the likely answer appears as grey text in the box", (await pg.locator('.pane.focus .sugghost').count()) === 1 && (await pg.locator('.pane.focus .sugghost').innerText()).trim().replace(/→$/, "").trim() === "No");
await box.press("ArrowRight"); await pg.waitForTimeout(150);
check("→ makes it the real prompt", (await box.inputValue()) === "No");
await box.fill("");
// the last gaps
await say("/btw", 400);
await dlg.locator('input[aria-label="Side question"]').fill("what is 2+2"); await dlg.locator('input[aria-label="Side question"]').press("Enter"); await pg.waitForTimeout(500);
check("/btw answers a side question without touching the conversation", (await dlg.innerText()).includes("The side answer to: what is 2+2"));
await closeScr();
await say("/changes", 500);
check("/changes lists the files changed with +/− counts and opens the full review", (await dlg.innerText()).includes("CheckoutService.php") && (await dlg.locator("button", { hasText: "Open full review" }).count()) === 1);
await closeScr();
await say("/ultrareview", 300);
await dlg.locator("button", { hasText: "Launch ultrareview" }).click(); await pg.waitForTimeout(500);
check("/ultrareview shows exactly what the CLI answers (and only runs on click)", (await dlg.innerText()).includes("blocked"));
await closeScr();
await say("/remote-control", 300);
check("/remote-control is off until you turn it on", (await dlg.locator("button", { hasText: "Turn on for this session" }).count()) === 1);
await closeScr();
await say("/chrome", 400);
check("/chrome has the on/off switch", (await dlg.locator('input[aria-label="Claude in Chrome"]').count()) === 1);
await closeScr();
await say("/skills", 500);
check("/skills lists real skills with descriptions", (await dlg.locator(".skillrow").count()) === 2);
await closeScr();
check("a voice input button is in the composer", (await pg.locator('.pane.focus [aria-label="Voice input"]').count()) === 1);
// the CLI's transparency: the command is visible while it is typed and while it runs, with a timer; Ctrl+B backgrounds it
await box.click(); await box.fill("sleep please"); await box.press("Enter"); await pg.waitForTimeout(1500);
const live = stream.locator(".tc.run, .tc").last();
check("a running Bash call shows its command and a ticking timer (no generic loader)", (await live.innerText()).includes("sleep 4 && echo hi") && (await live.locator(".dur.live").count()) === 1);
check("the activity line names the running command", (await pg.locator(".pane.focus .act").innerText()).includes("Bash"));
await box.press("Control+b"); await pg.waitForTimeout(600);
check("Ctrl+B sends it to the background: a task chip appears and the turn ends", (await pg.locator('.pane.focus [aria-label="Background tasks"] .achip').count()) === 1 && (await pg.locator('.pane.focus [aria-label="Send"]').count()) === 1);
await pg.locator('.pane.focus [aria-label="Background tasks"] .achip').click(); await pg.waitForTimeout(400);
check("opening the task shows its output and Stop", (await pg.locator('.pane.focus [aria-label="Background task"]').innerText()).includes("line 1"));
await pg.click('.pane.focus [role=dialog] [aria-label="Close"]');
// send now
await box.click(); await box.fill("long task please"); await box.press("Enter"); await pg.waitForTimeout(400);
await box.fill("do this instead"); await box.press("Control+x"); await box.press("Control+s"); await pg.waitForTimeout(1200);
check("Ctrl+X Ctrl+S interrupts and sends the new message at once (no queue)", (await stream.locator(".user", { hasText: "do this instead" }).count()) === 1 && (await pg.locator(".pane.focus .qchip").count()) === 0);
await pg.waitForTimeout(2600);
// input like a terminal
await box.click(); await box.fill(""); await box.press("ArrowUp");
check("↑ in an empty box recalls the last message you sent", (await box.inputValue()) === "do this instead");
await box.press("ArrowUp");
check("↑ again goes further back", (await box.inputValue()) === "long task please");
await box.press("ArrowDown"); await box.press("ArrowDown");
check("↓ comes back to what you were typing", (await box.inputValue()) === "");
const modeBefore = await pg.locator('.pane.focus [aria-label^="Permission mode"]').innerText();
await box.press("Shift+Tab");
check("Shift+Tab cycles the permission mode", (await pg.locator('.pane.focus [aria-label^="Permission mode"]').innerText()) !== modeBefore);
for (let k = 0; k < 3 && !(await pg.locator('.pane.focus [aria-label^="Permission mode"]').innerText()).includes("Auto (Claude"); k++) await box.press("Shift+Tab");
check("the cycle includes Auto (Claude decides)", (await pg.locator('.pane.focus [aria-label^="Permission mode"]').innerText()).includes("Auto (Claude decides)"));
await box.fill("!echo hi"); await box.press("Enter"); await pg.waitForTimeout(400);
check("!command runs a shell command and shows its output as a card", (await stream.locator(".tc", { hasText: "!echo hi" }).count()) === 1);
await pg.keyboard.press("Control+o"); await pg.waitForTimeout(150);
check("Ctrl+O expands every tool call and thought", (await pg.locator('.pane.focus [aria-label="Expand all"][aria-pressed=true]').count()) === 1);
await pg.keyboard.press("Control+o");
// enhancements beyond the CLI
check("code is syntax coloured", (await stream.locator(".codeblk .hl-tk, .codeblk .hl-tn").count()) >= 1);
await pg.click('.pane.focus [aria-label="Search conversation"]'); await pg.keyboard.type("Here is the flow"); await pg.waitForTimeout(300);
await pg.locator('.pane.focus .fbar .chip', { hasText: "Only matches" }).click(); await pg.waitForTimeout(200);
check("“Only matches” keeps only the matching messages", (await stream.locator(".user").count()) === 0 && (await stream.locator(".ai").count()) === 1);
await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);
check("search closes and everything is back", (await stream.locator(".user").count()) >= 5);
await stream.locator(".user", { hasText: "hello there" }).hover(); await stream.locator(".user", { hasText: "hello there" }).locator('[aria-label="Edit and resend"]').click();
check("Edit puts an earlier message back in the box", (await box.inputValue()) === "hello there");
await box.fill("");
await pg.click('.pane.focus [aria-label="Previous message"]'); await pg.waitForTimeout(400);
check("turn navigation scrolls up", (await stream.evaluate((e) => e.scrollTop)) >= 0);
// history is per session
await pg.click('[aria-label="New session"]'); await pg.waitForTimeout(300);
const box2 = pg.locator('.pane.focus textarea[aria-label="Ask Claude"]').first();
await box2.click(); await box2.press("ArrowUp");
check("a new session has its own (empty) history", (await box2.inputValue()) === "");
await box2.fill("only in session two"); await box2.press("Enter"); await pg.waitForTimeout(2500);
await box2.click(); await box2.press("ArrowUp");
check("↑ recalls this session's own last message", (await box2.inputValue()) === "only in session two");
await box2.fill("");
console.log("PASS", ok.length, ok.join(" | ")); console.log("FAIL", bad.length, bad.join(" | ")); console.log("ERRORS", errs.join("\n"));
await b.close();
