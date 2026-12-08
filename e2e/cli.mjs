// The Claude CLI view: the real interactive claude in terminals (a demo stand-in here), split, with Tern's input bar.
import { chromium } from "playwright-core";
const b = await chromium.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
const pg = await (await b.newContext({ viewport: { width: 1600, height: 950 } })).newPage();
const errs = []; pg.on("pageerror", (e) => errs.push("PAGEERR " + e.message)); pg.on("console", (m) => m.type() === "error" && !m.text().includes("404") && errs.push("CONSOLE " + m.text()));
const ok = [], bad = []; const check = (n, c) => (c ? ok : bad).push(n);
await pg.goto("http://localhost:1420/"); await pg.waitForTimeout(400);
await pg.evaluate(() => localStorage.removeItem("tern.cli.v1"));
await pg.click('[aria-label="Open folder"]'); await pg.waitForTimeout(500);
const writes = () => pg.evaluate(() => (window.__termWrites ?? []).filter(([id]) => id.startsWith("cli-")).map(([, d]) => d));
const clear = () => pg.evaluate(() => { window.__termWrites = []; });

await pg.locator('nav [aria-label="Claude CLI"]').click(); await pg.waitForTimeout(700);
const view = pg.locator('section[aria-label="Claude CLI"]');
check("the left menu opens the Claude CLI view", await view.isVisible());
check("a pane runs the real interactive claude with its own session id (--session-id)", (await view.locator(".xterm-rows").innerText()).includes("claude --session-id"));
const box = view.locator('textarea[aria-label="Message the Claude CLI"]').first();
check("Tern's input bar is under the CLI and has the focus", await box.evaluate((e) => e === document.activeElement));

await clear(); await box.fill("fix the failing test"); await box.press("Enter"); await pg.waitForTimeout(250);
let w = await writes();
check("Enter types the message into the CLI and presses Enter", w[0] === "fix the failing test" && w[1] === "\r" && (await box.inputValue()) === "");
check("the pane takes its title from the first message", (await view.locator(".clititle").first().innerText()) === "fix the failing test");

await clear(); await box.type("line one"); await box.press("Alt+Enter"); await box.type("line two"); await box.press("Shift+Enter"); await box.type("three");
const v3 = await box.inputValue(); check("⌥Enter and ⇧Enter add new lines in the bar " + JSON.stringify(v3), v3 === "line one\nline two\nthree");
await box.press("Enter"); await pg.waitForTimeout(250); w = await writes();
check("several lines go to the CLI as one paste, then Enter", w[0] === "\x1b[200~line one\nline two\nthree\x1b[201~" && w[1] === "\r");

await clear(); for (const k of ["ArrowDown", "Enter", "Escape", "Shift+Tab"]) await box.press(k); await box.press("Control+c"); await pg.waitForTimeout(100);
check("with the bar empty, ↓ Enter Esc ⇧Tab and Ctrl+C go to the CLI (for its own dialogs)", JSON.stringify(await writes()) === JSON.stringify(["\x1b[B", "\r", "\x1b", "\x1b[Z", "\x03"]));
await clear(); await box.type("abc"); await box.press("ArrowLeft"); await pg.waitForTimeout(50);
check("with text in the bar, arrows edit the text and nothing goes to the CLI", (await writes()).length === 0);

await view.locator('[aria-label="Improve"]').first().click(); await pg.waitForTimeout(500);
check("✨ Improve rewrites the draft in the bar (not sent)", (await box.inputValue()) !== "abc" && (await writes()).length === 0);
await view.locator("button", { hasText: "↶ Original" }).click();
check("↶ Original puts the draft back", (await box.inputValue()) === "abc");
await box.fill("");

await view.locator('[aria-label="New CLI session"]').click(); await pg.waitForTimeout(700);
check("Split adds a second CLI session side by side", (await view.locator(".clipane").count()) === 2);
const ids = await view.locator(".cliphead .mono").allInnerTexts();
check("each pane is its own session", ids.length === 2 && ids[0] !== ids[1]);
check("the new pane has the focus", await view.locator(".clipane").nth(1).evaluate((e) => e.classList.contains("focus")));
await view.locator(".clipane").nth(1).locator('[aria-label="Close CLI session"]').click(); await pg.waitForTimeout(200);
check("✕ closes a pane", (await view.locator(".clipane").count()) === 1);

await view.locator('[aria-label="Restart CLI"]').click(); await pg.waitForTimeout(800);
check("↻ restarts claude with the same conversation (--resume)", (await view.locator(".xterm-rows").innerText()).includes("claude --resume"));

// the rich view beside the CLI, read live from the session log
await view.locator('[aria-label="Rich view"]').click(); await pg.waitForTimeout(1800);
const rich = view.locator('[aria-label="Rich view of this session"]');
check("Rich opens the session beside the CLI: your message, a tool card, rendered text", (await rich.locator(".user").count()) >= 1 && (await rich.locator(".tc").count()) >= 1 && (await rich.locator("strong", { hasText: "item count" }).count()) === 1);
check("each turn shows its tokens (counted once per API message)", (await rich.locator(".cliturn").first().innerText()).startsWith("40.1k in · 120 out"));
check("the pane header shows how full the context is", /^\d+%$/.test((await view.locator(".clictx").innerText()).trim()));
await box.click(); await pg.keyboard.press("Meta+f"); await pg.waitForTimeout(200);
const find = rich.locator('input[aria-label="Search this conversation"]');
check("⌘F opens search over the whole conversation", await find.evaluate((e) => e === document.activeElement));
await find.fill("drawer"); await pg.waitForTimeout(300);
check("matches are counted and highlighted", /^\d+ \/ [2-9]/.test(await rich.locator(".fcount").innerText()) && await pg.evaluate(() => (CSS.highlights?.get("clifind")?.size ?? 0) >= 2));
const c1 = await rich.locator(".fcount").innerText(); await find.press("Enter");
check("Enter goes to the next match", (await rich.locator(".fcount").innerText()) !== c1);
await find.press("Escape"); await pg.waitForTimeout(100);
check("Esc closes search and clears the highlights", (await find.count()) === 0 && await pg.evaluate(() => !CSS.highlights?.get("clifind")));
await view.locator('[aria-label="Rich view"]').click(); await pg.waitForTimeout(150);
check("Rich toggles off again", (await rich.count()) === 0);

await pg.reload(); await pg.waitForTimeout(800);
if (await pg.locator('[aria-label="Open folder"]').count()) { await pg.click('[aria-label="Open folder"]'); await pg.waitForTimeout(500); }
if (!(await view.isVisible())) { await pg.locator('nav [aria-label="Claude CLI"]').click(); await pg.waitForTimeout(700); }
check("panes and titles come back after a restart of Tern", (await view.locator(".clititle").first().innerText()) === "fix the failing test");

await box.fill("one more"); await box.press("Enter"); await pg.waitForTimeout(200);
await view.locator('[aria-label="Open in chat"]').click(); await pg.waitForTimeout(800);
check("Open in chat moves the conversation to the chat view", !(await view.isVisible()) && (await pg.locator(".pane.focus .stream").count()) > 0);
check("no page errors", errs.length === 0);
console.log(`\ncli: ${ok.length} passed, ${bad.length} failed`); for (const x of ok) console.log("  ✓ " + x); for (const x of bad) console.log("  ✗ " + x); for (const e of errs) console.log("  ! " + e);
await b.close(); process.exit(bad.length ? 1 : 0);
