import { chromium } from "playwright-core";
const b = await chromium.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
const pg = await (await b.newContext({ viewport: { width: 1440, height: 900 } })).newPage();
const errs = []; pg.on("pageerror", (e) => errs.push("PAGEERR " + e.message)); pg.on("console", (m) => m.type() === "error" && errs.push("CONSOLE " + m.text()));
const ok = []; const bad = [];
const check = (n, c) => (c ? ok : bad).push(n);
await pg.addInitScript(() => { const k = "tern.settings.v1"; const s = JSON.parse(localStorage.getItem(k) || "{}"); if (!s.claudeEngine) localStorage.setItem(k, JSON.stringify({ ...s, claudeEngine: "stream" })); }); // these tests cover the Stream engine
await pg.goto("http://localhost:1420/"); await pg.waitForTimeout(500);
check("welcome shown", await pg.locator(".welcome").count() === 1);
await pg.screenshot({ path: "e2e/out/0-welcome.png" });
await pg.click('[aria-label="Open folder"]'); await pg.waitForTimeout(500);
check("project tab", (await pg.locator(".ptab").innerText()).includes("shop-api"));
check("Claude is closed by default", (await pg.locator(".island.claude").count()) === 0);
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(300);
check("⌘` opens Claude with the cursor in the composer", (await pg.locator(".island.claude").count()) === 1 && (await pg.evaluate(() => document.activeElement?.getAttribute("aria-label"))) === "Ask Claude");
check("tree has app dir", (await pg.locator(".trow").allInnerTexts()).some((t) => t.includes("app")));
await pg.click(".trow:has-text('app')"); await pg.waitForTimeout(150);
await pg.click(".trow:has-text('Services')"); await pg.waitForTimeout(150);
await pg.click(".trow:has-text('CheckoutService.php')"); await pg.waitForTimeout(500);
check("editor shows PHP", (await pg.locator(".cm-content").innerText()).includes("CheckoutService"));
check("git M marker", (await pg.locator(".trow:has-text('CheckoutService.php') .gcode").innerText()) === "M");
check("syntax highlighted (spans colored)", await pg.locator(".cm-content span[class*='ͼ']").count() > 5);
// type then dirty
await pg.locator(".cm-content").click(); await pg.keyboard.type("// hi"); await pg.waitForTimeout(100);
check("dirty dot after typing", await pg.locator(".tab.active .cdot").count() === 1);
await pg.keyboard.press("Meta+s"); await pg.waitForTimeout(300);
check("saved toast", (await pg.locator(".status").innerText()).includes("Saved"));
// JetBrains shortcuts in editor
await pg.keyboard.press("Meta+/"); await pg.waitForTimeout(100);
check("cmd+/ comments line", (await pg.locator(".cm-line").first().innerText()).length > 0);
await pg.keyboard.press("Meta+d"); await pg.waitForTimeout(100);
// double shift
await pg.keyboard.press("Shift"); await pg.waitForTimeout(80); await pg.keyboard.press("Shift"); await pg.waitForTimeout(400);
check("double shift opens search", await pg.locator('[aria-label="Search everywhere"][role=dialog]').count() === 1);
await pg.keyboard.type("ord"); await pg.waitForTimeout(300);
check("search finds Order.php", (await pg.locator(".mrow").allInnerTexts()).some((t) => t.includes("Order.php")));
await pg.screenshot({ path: "e2e/out/2-search.png" });
await pg.keyboard.press("Enter"); await pg.waitForTimeout(400);
check("opened file is NOT modified by Enter", (await pg.locator(".cm-line").first().innerText()).includes("<?php") && await pg.locator(".tab:has-text('Order.php') .cdot").count() === 0);
check("enter opens file in tab", await pg.locator(".tab:has-text('Order.php')").count() === 1);
// action search
await pg.keyboard.press("Meta+Shift+a"); await pg.waitForTimeout(300);
await pg.keyboard.type("switch proj"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(400);
check("find action runs Switch Project", await pg.locator('[role=dialog][aria-label="Switch project"]').count() === 1);
await pg.screenshot({ path: "e2e/out/3-switcher.png" }); await pg.keyboard.press("Escape");
// panels toggle
await pg.keyboard.press("Meta+1"); await pg.waitForTimeout(200);
check("cmd+1 hides tree", await pg.locator(".island.tree").count() === 0);
await pg.keyboard.press("Meta+1"); await pg.waitForTimeout(200);
// Claude
await pg.keyboard.press("Meta+Alt+n"); await pg.waitForTimeout(200);
check("new session tab", await pg.locator(".stab").count() === 1);
await pg.fill('[aria-label="Ask Claude"]', "make checkout idempotent"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(2200);
const stream = await pg.locator(".stream").innerText();
check("claude reply streamed", stream.includes("demo reply") && stream.includes("Read"));
check("session done", await pg.locator(".stab .sdot").count() === 1);
await pg.screenshot({ path: "e2e/out/4-claude.png" });
// the changes bar can be hidden
if (await pg.locator(".changes").count()) { await pg.click('.changes [aria-label="Hide changes bar"]'); await pg.waitForTimeout(150); check("the files-changed bar can be hidden", (await pg.locator(".changes").count()) === 0); }
// review
await pg.keyboard.press("Meta+Alt+d"); await pg.waitForTimeout(800);
check("review shows diff view", await pg.locator(".cm-mergeView").count() === 1);
check("review lists changed file", (await pg.locator(".rfile").allInnerTexts()).some((t) => t.includes("CheckoutService")));
await pg.screenshot({ path: "e2e/out/5-review.png" });
await pg.keyboard.press("Meta+Alt+d"); await pg.waitForTimeout(300);
await pg.screenshot({ path: "e2e/out/1-workspace.png" });
console.log("PASS", ok.length, ok.join(" | ")); console.log("FAIL", bad.length, bad.join(" | ")); console.log("ERRORS", errs.join("\n"));
await b.close();
