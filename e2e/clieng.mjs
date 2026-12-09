// The chat's CLI engine (the real interactive claude hidden behind the chat), with the in-browser stand-in.
import { chromium } from "playwright-core";
const b = await chromium.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
const pg = await (await b.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
const errs = []; pg.on("pageerror", (e) => errs.push("PAGEERR " + e.message)); pg.on("console", (m) => m.type() === "error" && !m.text().includes("404") && errs.push("CONSOLE " + m.text()));
const ok = [], bad = []; const check = (n, c) => (c ? ok : bad).push(n);
await pg.goto("http://localhost:1420/"); await pg.waitForTimeout(400);
await pg.click('[aria-label="Open folder"]'); await pg.waitForTimeout(500);
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(300);
const box = pg.locator('textarea[aria-label="Ask Claude"]').first();
const stream = pg.locator(".pane.focus .stream");
const say = async (t, wait) => { await box.click(); await box.fill(t); await box.press("Enter"); await pg.waitForTimeout(wait); };

const chip = pg.locator('.pane.focus [aria-label="Engine"]');
await say("hello there", 2500);
check("a new session starts on the CLI engine (the default)", (await chip.innerText()) === "CLI");
await chip.click(); await pg.waitForTimeout(300);
check("the chip switches it to the Stream engine", (await chip.innerText()) === "Stream" && (await pg.locator('.pane.focus [aria-label="CLI screen"]').count()) === 0);
check("a Stream session has Continue in terminal", (await pg.locator('.pane.focus [aria-label="Continue in terminal"]').count()) === 1);
await say("on stream", 2600);
await chip.click(); await pg.waitForTimeout(300);
check("…and back to CLI", (await chip.innerText()) === "CLI" && (await pg.locator('.pane.focus [aria-label="CLI screen"]').count()) === 1);
check("a CLI session has one terminal chip (its CLI screen), not Continue in terminal", (await pg.locator('.pane.focus [aria-label="Continue in terminal"]').count()) === 0);
const users0 = await stream.locator(".user").count();
await say("hello again", 2600);
check("the same chat keeps going on the CLI engine (your message, Claude's reply)", (await stream.locator(".user").count()) === users0 + 1 && (await stream.innerText()).includes("demo reply"));

// a screen that needs Claude's -p control channel opens the CLI's own version instead
await say("/mcp", 600);
const drawer = pg.locator('.pane.focus [aria-label="CLI screen"].clidrawer');
check("/mcp hands over to the real CLI and shows its screen", await drawer.isVisible() && (await drawer.locator(".xterm-rows").innerText()).includes("Claude Code (demo CLI engine)"));
check("the CLI screen fills the chat pane (input box covered too), Back to chat at the top", (await drawer.locator('[aria-label="Back to chat"]').count()) === 1 && await pg.evaluate(() => { const d = document.querySelector(".pane.focus .clidrawer").getBoundingClientRect(); const c = document.querySelector(".pane.focus .composer").getBoundingClientRect(); return d.top <= c.top && d.bottom >= c.bottom; }));
check("…not Tern's own MCP screen", (await pg.locator('.pane.focus [aria-label="Claude Code MCP"], .pane.focus .screen').count()) === 0);
check("…and the chat is not left 'working'", (await pg.locator('.pane.focus [aria-label="Stop"]').count()) === 0);

// any command Tern does not handle itself runs in the CLI, which shows whatever it shows
await drawer.locator('[aria-label="Close CLI screen"]').click(); await pg.waitForTimeout(200);
await say("/auto-mode-setup", 600);
check("an interactive CLI command (/auto-mode-setup) shows the real CLI for its options", await drawer.isVisible() && (await drawer.innerText()).includes("/auto-mode-setup runs in the CLI"));

// a command that logs its result closes the CLI by itself and shows the result in the chat
await drawer.locator('[aria-label="Close CLI screen"]').click(); await pg.waitForTimeout(200);
await say("/status", 300);
check("/status opens the CLI's own screen", await drawer.isVisible());
await pg.waitForTimeout(900);
check("…and when the CLI says the command is done, it closes by itself", (await drawer.count()) === 0);
check("…with the command's result shown in the chat", (await stream.locator(".notice", { hasText: "Status dialog dismissed" }).count()) === 1);

// a paragraph the CLI logged at once is written out, like the Stream engine
await say("give me a block reply", 150);
const partial = (await stream.locator(".ai, .rich, .md").last().innerText()).length;
await pg.waitForTimeout(1600);
const full = (await stream.locator(".ai, .rich, .md").last().innerText()).length;
check(`a paragraph that arrives at once is written out progressively (${partial} → ${full} chars)`, partial > 0 && partial < full && full > 500);
// live streaming through the proxy: a stream that broke off leaves nothing behind, and the streamed answer shows once
await say("show a live retry", 1300);
const page = await stream.innerText();
check("a live stream that broke off (the CLI retried) leaves no trace", !page.includes("BROKEN-OFF-ATTEMPT"));
check("a paragraph that streamed live shows once (not written out again)", page.split("Live streamed answer.").length === 2);
await say("/auto-mode-setup", 400);

// typing in the real CLI shows in the chat too
const u1 = await stream.locator(".user").count();
await drawer.locator(".xterm").click(); await pg.keyboard.type("typed in the cli"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(2600);
check("a message typed in the CLI itself appears in the chat, with Claude's reply", (await stream.locator(".user").count()) === u1 + 1 && (await stream.locator(".user").last().innerText()).includes("typed in the cli"));
await drawer.locator('[aria-label="Close CLI screen"]').click(); await pg.waitForTimeout(200);
check("✕ closes the CLI screen", (await drawer.count()) === 0);
await pg.locator('.pane.focus [aria-label="CLI screen"]').click(); await pg.waitForTimeout(300);
check("the CLI screen chip opens it again, with what it showed before", (await pg.locator('.pane.focus .clidrawer .xterm-rows').innerText()).includes("typed in the cli"));
await pg.locator('.pane.focus [aria-label="Close CLI screen"]').click();

// a question only the CLI can take: a card in the chat (no popup); you open the CLI when you want
await say("trigger a cli dialog please", 400);
const wait = pg.locator('.pane.focus [aria-label="Waiting in the CLI"]');
check("a question only the CLI can take shows as a card in the chat, not a popup", await wait.isVisible() && (await pg.locator('.pane.focus .clidrawer').count()) === 0 && (await wait.innerText()).includes("safety check"));
await wait.locator("button", { hasText: "Answer in CLI" }).click(); await pg.waitForTimeout(300);
check("Answer in CLI opens the real CLI", await pg.locator('.pane.focus .clidrawer').isVisible());
await pg.locator('.pane.focus [aria-label="Back to chat"]').click(); await pg.waitForTimeout(2600);
check("…and the card goes when the CLI goes on", (await wait.count()) === 0);
await pg.waitForTimeout(1500);

// a mode chosen during a turn: the chip says it applies after the turn, then it does
await say("give me a long reply", 500);
const modeChip = pg.locator('.pane.focus [aria-label^="Permission mode"]');
const before = (await modeChip.innerText()).trim();
await modeChip.click(); await pg.waitForTimeout(1200);
check("changing the mode during a turn shows both: what the CLI runs now and what comes after the turn", (await modeChip.innerText()).includes(before + " →") && (await modeChip.innerText()).includes("after this turn"));
await pg.waitForFunction(() => !document.querySelector('.pane.focus [aria-label="Stop"]'), null, { timeout: 20000 }); await pg.waitForTimeout(600);
check("…and when the turn ends, the chip shows the new mode", !(await modeChip.innerText()).includes("after this turn") && (await modeChip.innerText()).trim() !== before);

// no Tern queue on the CLI engine: a message typed while Claude works goes straight to the CLI (it queues it itself)
await say("first long task", 300);
const n0 = await stream.locator(".user").count();
await say("second, typed while working", 300);
check("while Claude works, the next message goes straight to the CLI (no Tern queue)", (await stream.locator(".user").last().innerText()).includes("second, typed while working") && (await pg.locator('.pane.focus .queued, .pane.focus [aria-label="Queued messages"]').count()) === 0);
await pg.waitForTimeout(5000);

// the context ring on a CLI session: filled from the CLI's status line; clicking shows Tern's context screen (no error)
const ring = pg.locator('.pane.focus [aria-label^="Context"]');
check("the context ring shows on a CLI session (from the CLI's status line)", (await ring.count()) === 1 && /\d+% full/.test(await ring.getAttribute("aria-label")));
await ring.click(); await pg.waitForTimeout(400);
const scr = await pg.locator('.pane.focus .screen').innerText().catch(() => "");
check("clicking it shows how full the context is, in the chat (not 'not available')", scr.includes("Context") && scr.includes("From cache") && !/not available/i.test(scr) && (await pg.locator('.pane.focus .clidrawer').count()) === 0);
check("…with the CLI's own /context for the full breakdown", scr.includes("Full breakdown"));
await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);

// /usage on the CLI engine: Tern's own usage screen, answered by the session's hidden Stream helper (no model call)
await say("/usage", 1200);
check("/usage shows Tern's usage screen on a CLI session (not the CLI's)", (await pg.locator('.pane.focus .clidrawer').count()) === 0 && /5-hour|Plan/.test(await pg.locator('.pane.focus .screen').innerText().catch(() => "")));
await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);

// nothing shows twice: your message echoed back by the CLI, or the same answer arriving twice
const u0 = await stream.locator(".user").count();
await say("double check this", 2400);
const pg2 = await stream.innerText();
check("your message shows once even if the CLI reports it back", (await stream.locator(".user", { hasText: "double check this" }).count()) === 1);
check("an answer that arrives twice shows once", pg2.split("Only once, please.").length === 2);

// background agents: still running after the turn ends (the chat said "finished" while the CLI's were working)
await say("start background reviewers", 1200);
const bg = pg.locator('.pane.focus [aria-label="Background agents"]');
check("after the turn, background agents still show as working", await bg.isVisible() && (await bg.innerText()).includes("2 agents are still working"));
check("…and are not counted as finished", !(await pg.locator('.pane.focus').innerText()).includes("2 finished"));
await pg.waitForTimeout(2600);
check("when they really finish, that line goes", (await bg.count()) === 0);

// ✨ Improve works without the -p control channel
await box.click(); await box.fill("fix teh test pls"); await pg.locator('.pane.focus [aria-label="Improve prompt"]').click(); await pg.waitForTimeout(800);
check("✨ Improve works on the CLI engine through its helper (rewrites the draft, nothing sent)", (await box.inputValue()).includes("Fix the failing checkout test"));
await box.fill("");

// the conversation goes on across engines
await chip.click(); await pg.waitForTimeout(300);
await say("and stream again", 2600);
check("switching engines keeps the conversation going", (await chip.innerText()) === "Stream" && (await stream.locator(".user").last().innerText()).includes("and stream again"));

// default engine for new sessions
await pg.keyboard.press("Meta+Comma"); await pg.waitForTimeout(300);
const seg = pg.locator('[aria-label="Engine cli"]');
check("Settings has a default engine for new sessions", (await seg.count()) === 1);
await seg.click(); await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);
await pg.evaluate(() => window.dispatchEvent(new Event("noop")));
check("no page errors", errs.length === 0);
console.log(`\nclieng: ${ok.length} passed, ${bad.length} failed`); for (const x of ok) console.log("  ✓ " + x); for (const x of bad) console.log("  ✗ " + x); for (const e of errs) console.log("  ! " + e);
await b.close(); process.exit(bad.length ? 1 : 0);
