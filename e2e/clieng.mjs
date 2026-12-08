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

await say("hello there", 2500);
const chip = pg.locator('.pane.focus [aria-label="Engine"]');
check("a session starts on the Stream engine (claude -p)", (await chip.innerText()) === "Stream");
await chip.click(); await pg.waitForTimeout(300);
check("the chip switches the session to the CLI engine", (await chip.innerText()) === "CLI" && (await pg.locator('.pane.focus [aria-label="CLI screen"]').count()) === 1);
const users0 = await stream.locator(".user").count();
await say("hello again", 2600);
check("the same chat keeps going on the CLI engine (your message, Claude's reply)", (await stream.locator(".user").count()) === users0 + 1 && (await stream.innerText()).includes("demo reply"));

// a screen that needs Claude's -p control channel opens the CLI's own version instead
await say("/mcp", 600);
const drawer = pg.locator('.pane.focus [aria-label="CLI screen"].clidrawer');
check("/mcp hands over to the real CLI and shows its screen in the drawer", await drawer.isVisible() && (await drawer.locator(".xterm-rows").innerText()).includes("Claude Code (demo CLI engine)"));
check("…not Tern's own MCP screen", (await pg.locator('.pane.focus [aria-label="Claude Code MCP"], .pane.focus .screen').count()) === 0);
check("…and the chat is not left 'working'", (await pg.locator('.pane.focus [aria-label="Stop"]').count()) === 0);

// typing in the real CLI shows in the chat too
const u1 = await stream.locator(".user").count();
await drawer.locator(".xterm").click(); await pg.keyboard.type("typed in the cli"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(2600);
check("a message typed in the CLI itself appears in the chat, with Claude's reply", (await stream.locator(".user").count()) === u1 + 1 && (await stream.locator(".user").last().innerText()).includes("typed in the cli"));
await drawer.locator('[aria-label="Close CLI screen"]').click(); await pg.waitForTimeout(200);
check("✕ closes the CLI screen", (await drawer.count()) === 0);
await pg.locator('.pane.focus [aria-label="CLI screen"]').click(); await pg.waitForTimeout(300);
check("the CLI screen chip opens it again, with what it showed before", (await pg.locator('.pane.focus .clidrawer .xterm-rows').innerText()).includes("typed in the cli"));
await pg.locator('.pane.focus [aria-label="Close CLI screen"]').click();

// ✨ Improve works without the -p control channel
await box.click(); await box.fill("fix teh test pls"); await pg.locator('.pane.focus [aria-label="Improve prompt"]').click(); await pg.waitForTimeout(800);
check("✨ Improve works on the CLI engine (rewrites the draft, nothing sent)", (await box.inputValue()) !== "fix teh test pls" && (await box.inputValue()).length > 0);
await box.fill("");

// and back
await chip.click(); await pg.waitForTimeout(300);
check("the chip switches back to Stream", (await chip.innerText()) === "Stream" && (await pg.locator('.pane.focus [aria-label="CLI screen"]').count()) === 0);
await say("and stream again", 2600);
check("…and the conversation continues there", (await stream.locator(".user").last().innerText()).includes("and stream again"));

// default engine for new sessions
await pg.keyboard.press("Meta+Comma"); await pg.waitForTimeout(300);
const seg = pg.locator('[aria-label="Engine cli"]');
check("Settings has a default engine for new sessions", (await seg.count()) === 1);
await seg.click(); await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);
await pg.evaluate(() => window.dispatchEvent(new Event("noop")));
check("no page errors", errs.length === 0);
console.log(`\nclieng: ${ok.length} passed, ${bad.length} failed`); for (const x of ok) console.log("  ✓ " + x); for (const x of bad) console.log("  ✗ " + x); for (const e of errs) console.log("  ! " + e);
await b.close(); process.exit(bad.length ? 1 : 0);
