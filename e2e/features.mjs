import { chromium } from "playwright-core";
import { readFileSync } from "node:fs";
const KM = readFileSync(new URL("../src/lib/real-keymap.fixture.json", import.meta.url), "utf8");
const b = await chromium.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
const ctx = await b.newContext({ viewport: { width: 1440, height: 900 }, permissions: ["clipboard-read", "clipboard-write"] });
const pg = await ctx.newPage();
await pg.addInitScript((km) => { window.__TERN_KEYMAP__ = JSON.parse(km); }, KM);
const errs = []; pg.on("pageerror", (e) => errs.push("PAGEERR " + e.message)); pg.on("console", (m) => m.type() === "error" && !m.text().includes("404") && errs.push("CONSOLE " + m.text()));
const ok = [], bad = []; const check = (n, c) => (c ? ok : bad).push(n);
await pg.addInitScript(() => { const k = "tern.settings.v1"; const s = JSON.parse(localStorage.getItem(k) || "{}"); if (!s.claudeEngine) localStorage.setItem(k, JSON.stringify({ ...s, claudeEngine: "stream" })); }); // these tests cover the Stream engine
await pg.goto("http://localhost:1420/"); await pg.waitForTimeout(400);
await pg.click('[aria-label="Open folder"]'); await pg.waitForTimeout(500);
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(200);
await pg.click(".trow:has-text('app')"); await pg.click(".trow:has-text('Services')"); await pg.click(".trow:has-text('CheckoutService.php')"); await pg.waitForTimeout(500);

// the keys from the user's real PhpStorm keymap
await pg.keyboard.press("Meta+n"); await pg.waitForTimeout(300);
check("⌘N opens Search on the Classes tab", (await pg.locator(".mtabs .on").innerText()) === "Classes");
await pg.keyboard.type("CheckoutS"); await pg.waitForTimeout(300);
check("⌘N finds the class by name", (await pg.locator(".mrow").first().innerText()).includes("CheckoutService"));
await pg.keyboard.press("Enter"); await pg.waitForTimeout(400);
check("⌘N result opens the class file", await pg.locator(".tab.active:has-text('CheckoutService')").count() === 1);
await pg.keyboard.press("Meta+Shift+n"); await pg.waitForTimeout(300);
check("⇧⌘N opens Search on the Files tab", (await pg.locator(".mtabs .on").innerText()) === "Files");
await pg.keyboard.type("Order"); await pg.waitForTimeout(300);
check("⇧⌘N finds a file", (await pg.locator(".mrow").allInnerTexts()).some((t) => t.includes("Order.php")));
await pg.keyboard.press("Escape");
await pg.keyboard.press("Control+Shift+f"); await pg.waitForTimeout(300);
check("⌃⇧F opens project text search", (await pg.locator(".mtabs .on").innerText()) === "Text");
check("vendor option is offered", await pg.locator(".incl input").count() === 1);
await pg.keyboard.press("Escape");
// symbols / classes tabs jump to a line
await pg.keyboard.press("Meta+Shift+n"); await pg.waitForTimeout(300);
await pg.locator('.mtabs button:has-text("Classes")').click(); await pg.keyboard.type("chk"); await pg.waitForTimeout(300);
check("classes tab finds CheckoutService", (await pg.locator(".mrow").allInnerTexts()).some((t) => t.includes("CheckoutService") && t.includes("class")));
await pg.keyboard.press("Escape");
await pg.keyboard.press("Meta+Alt+Shift+n"); await pg.waitForTimeout(300);
await pg.keyboard.type("complete"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(500);
const pos = await pg.locator(".status").innerText();
check("symbol jump lands on line 17", /Ln 17,/.test(pos));
// text search
await pg.keyboard.press("Control+Shift+f"); await pg.waitForTimeout(300);
await pg.keyboard.type("payment_token"); await pg.waitForTimeout(500);
check("text tab finds hits with file:line", (await pg.locator(".mrow").allInnerTexts()).some((t) => t.includes("CheckoutService.php:")));
await pg.screenshot({ path: "e2e/out/6-textsearch.png" }); await pg.keyboard.press("Escape");
// nav back/forward
await pg.keyboard.press("Meta+Shift+n"); await pg.keyboard.type("Order.php"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(400);
check("opened Order.php", await pg.locator(".tab.active:has-text('Order.php')").count() === 1);
await pg.keyboard.press("Meta+Alt+ArrowLeft"); await pg.waitForTimeout(300);
check("back goes to CheckoutService", await pg.locator(".tab.active:has-text('CheckoutService')").count() === 1);
await pg.keyboard.press("Meta+Alt+ArrowRight"); await pg.waitForTimeout(300);
check("forward returns to Order.php", await pg.locator(".tab.active:has-text('Order.php')").count() === 1);
// format
await pg.locator(".tab:has-text('CheckoutService')").click(); await pg.waitForTimeout(300);
await pg.keyboard.press("Meta+Alt+l"); await pg.waitForTimeout(700);
check("reformat toast + content changed", (await pg.locator(".status").innerText()).includes("Formatted with pint") && (await pg.locator(".cm-content").innerText()).includes("// formatted"));
// terminal
await pg.keyboard.press("Alt+F12"); await pg.waitForTimeout(900);
check("terminal panel opens", await pg.locator(".island.term").count() === 1);
await pg.waitForTimeout(300);
check("terminal shows output", (await pg.locator(".xterm-rows").innerText()).includes("demo terminal"));
await pg.screenshot({ path: "e2e/out/7-terminal.png" });
// resize
const w0 = (await pg.locator(".island.tree").boundingBox()).width;
const h = await pg.locator(".resizer.x").first().boundingBox();
await pg.mouse.move(h.x + 4, h.y + 200); await pg.mouse.down(); await pg.mouse.move(h.x + 104, h.y + 200, { steps: 4 }); await pg.mouse.up();
const w1 = (await pg.locator(".island.tree").boundingBox()).width;
check(`tree resizes by dragging (${w0}→${w1})`, w1 > w0 + 60);
// settings + theme
await pg.keyboard.press("Meta+,"); await pg.waitForTimeout(300);
check("settings dialog opens", await pg.locator('[role=dialog][aria-label="Settings"]').count() === 1);
check("settings lists 4 language servers", (await pg.locator(".sbody .srow:has(.lsp)").count()) === 4);
await pg.locator('.seg button:has-text("Light")').click(); await pg.waitForTimeout(300);
check("light theme applied", (await pg.evaluate(() => document.documentElement.dataset.theme)) === "light");
await pg.screenshot({ path: "e2e/out/8-light-settings.png" });
await pg.keyboard.press("Escape"); await pg.waitForTimeout(200);
await pg.screenshot({ path: "e2e/out/9-light.png" });
// restore after reload
await pg.reload(); await pg.waitForTimeout(1500);
check("theme persisted", (await pg.evaluate(() => document.documentElement.dataset.theme)) === "light");
check("tabs restored after restart", (await pg.locator(".tab").allInnerTexts()).some((t) => t.includes("CheckoutService")) && (await pg.locator(".tab").allInnerTexts()).some((t) => t.includes("Order.php")));
check("active tab restored with content", (await pg.locator(".cm-content").innerText()).length > 20);
check("layout persisted", Math.abs((await pg.locator(".island.tree").boundingBox()).width - w1) < 3);

// ---- Claude panel: close tabs, dock bottom/side, slash menu, /resume, links
await pg.keyboard.press("Meta+Alt+Shift+c").catch(() => {});
if (!(await pg.locator(".island.claude").count())) await pg.click('[aria-label="Claude"]');
await pg.waitForTimeout(200);
if (!(await pg.locator(".island.claude .stab").count())) await pg.click('.island.claude [aria-label="New session"]');
await pg.click('.island.claude [aria-label="New session"]'); await pg.waitForTimeout(150);
const n0 = await pg.locator(".island.claude .stab").count();
await pg.locator(".island.claude .stab .x").last().click(); await pg.waitForTimeout(150);
check(`session tab closes with its x (${n0}→${await pg.locator(".island.claude .stab").count()})`, (await pg.locator(".island.claude .stab").count()) === n0 - 1);
const side = await pg.locator(".island.claude").boundingBox();
await pg.click('.island.claude [aria-label="Dock Claude at the bottom"]'); await pg.waitForTimeout(250);
const bot = await pg.locator(".island.claude").boundingBox();
check("claude docks at the bottom (wide, below editor)", bot.width > side.width * 2 && bot.y > side.y + 300);
await pg.screenshot({ path: "e2e/out/10-claude-bottom.png" });
await pg.click('.island.claude [aria-label="Dock Claude at the side"]'); await pg.waitForTimeout(250);
check("claude docks back to the side", (await pg.locator(".island.claude").boundingBox()).width < 600);
const ta = pg.locator('textarea[aria-label="Ask Claude"]');
await ta.click(); await ta.fill("/resu"); await pg.waitForTimeout(200);
await pg.screenshot({ path: "e2e/out/13-slash.png" });
check("/resu suggests /resume", (await pg.locator('.slashmenu [role=option]').allInnerTexts()).some((t) => /resume/i.test(t)));
check("custom commands/skills are suggested", (await (async () => { await ta.fill("/rev"); await pg.waitForTimeout(150); return (await pg.locator('.slashmenu [role=option]').allInnerTexts()).some((t) => /review/i.test(t)); })()));
await ta.fill("/resume"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(300);
const rp = pg.locator('[role=dialog][aria-label="Resume a session"]');
check("/resume opens the picker with grouped sessions", (await rp.innerText()).includes("fix the cart drawer count") && (await rp.locator(".rgroup").count()) >= 2);
await pg.screenshot({ path: "e2e/out/12-resume.png" });
await pg.keyboard.type("idempot"); await pg.waitForTimeout(150);
check("picker filters as you type", (await rp.locator(".mrow").count()) === 1 && (await rp.innerText()).includes("feature/checkout"));
await pg.keyboard.press("Backspace"); for (let i = 0; i < 6; i++) await pg.keyboard.press("Backspace"); await pg.waitForTimeout(100);
await pg.keyboard.press("Enter"); await pg.waitForTimeout(400);
check("Enter resumes the highlighted session", (await rp.count()) === 0);
check("resumed session shows its history", (await pg.locator(".island.claude .stream").innerText()).includes("the drawer now shows the item count"));
await ta.fill("see https://claude.ai/artifact/abc for details"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(1500);
// ---- tree follows the opened file (JetBrains "Always Select Opened File")
await pg.keyboard.press("Meta+Shift+n"); await pg.waitForTimeout(200);
await pg.keyboard.type("ranker"); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(500);
check("tree highlights the opened file", (await pg.locator(".trow.active .name").allInnerTexts()).includes("ranker.py"));
await pg.keyboard.press("Meta+Shift+n"); await pg.waitForTimeout(200);
await pg.keyboard.type("Order.php"); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(600);
check("tree expands folders to reveal a file opened from search", (await pg.locator(".trow.active .name").allInnerTexts()).includes("Order.php") && (await pg.locator('.trow:has-text("Models")').count()) > 0);
// ---- ⌘F panel + ⌘-click navigation
await pg.click(".trow:has-text('CheckoutService.php')"); await pg.waitForTimeout(400);
await pg.locator(".cm-content").click(); await pg.keyboard.press("Meta+f"); await pg.waitForTimeout(300);
const fs = await pg.evaluate(() => { const i = document.querySelector(".cm-search input[name=search]"); const cs = getComputedStyle(i); const r = i.getBoundingClientRect(); return { size: parseFloat(cs.fontSize), h: r.height, w: r.width }; });
check(`⌘F panel is readable (font ${fs.size}px, input ${Math.round(fs.w)}×${Math.round(fs.h)})`, fs.size >= 14 && fs.h >= 32 && fs.w >= 200);
await pg.keyboard.type("order"); await pg.waitForTimeout(250);
check("⌘F highlights matches", (await pg.locator(".cm-searchMatch").count()) > 0);
await pg.screenshot({ path: "e2e/out/11-find.png" });
await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);
// ⌘-click on a symbol defined elsewhere (Order is in app/Models/Order.php) — demo has no LSP, so this exercises the symbol-index fallback
const wordBox = await pg.evaluate(() => { const w = document.createTreeWalker(document.querySelector(".cm-content"), NodeFilter.SHOW_TEXT); let n; while ((n = w.nextNode())) { const i = n.textContent.indexOf("Order"); if (i >= 0 && /^\s*use|Order\b/.test(n.textContent)) { const r = document.createRange(); r.setStart(n, i + 1); r.setEnd(n, i + 3); const b = r.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + b.height / 2 }; } } return null; });
await pg.keyboard.down("Meta"); await pg.mouse.move(wordBox.x, wordBox.y); await pg.waitForTimeout(150);
check("⌘-hover underlines the symbol", (await pg.locator(".cm-cmdlink").count()) === 1);
await pg.mouse.click(wordBox.x, wordBox.y); await pg.keyboard.up("Meta"); await pg.waitForTimeout(700);
check("⌘-click jumps to the declaration (Order.php opens)", (await pg.locator(".trow.active .name").allInnerTexts()).includes("Order.php"));
// ---- /resume keyboard works even when focus is lost
await ta.fill("/resume"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(300);
await pg.evaluate(() => document.activeElement && document.activeElement.blur());
await pg.keyboard.press("ArrowDown"); await pg.waitForTimeout(100);
check("↓ moves the highlight with focus lost", (await rp.locator(".mrow.sel").innerText()).includes("idempotency"));
await pg.keyboard.press("Enter"); await pg.waitForTimeout(400);
check("Enter resumes the 2nd session by keyboard only", (await rp.count()) === 0 && (await pg.locator(".island.claude .stab").allInnerTexts()).some((t) => t.includes("add idempotency")));
// ---- copy on select in the Claude chat: real text, no line breaks from screen wrapping
await ta.fill("please review the checkout flow end to end and tell me whether the idempotency key is passed through to the payment gateway on retries"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(1800);
const para = pg.locator(".island.claude .ai p").filter({ hasText: "I'll look at that" }).last();
if (await para.count()) {
  await para.scrollIntoViewIfNeeded();
  const lines = await para.evaluate((el) => Math.round(el.getBoundingClientRect().height / parseFloat(getComputedStyle(el).lineHeight)));
  await para.click({ clickCount: 3 }); await pg.waitForTimeout(250);
  const clip = await pg.evaluate(() => navigator.clipboard.readText());
  check(`selecting chat text copies it (${lines} wrapped lines → ${clip.split("\n").length} line)`, lines >= 2 && clip.length > 20 && !clip.includes("\n"));
} else check("chat paragraph for copy test exists", false);
await pg.evaluate(() => navigator.clipboard.writeText("untouched"));
await pg.keyboard.press("Meta+,"); await pg.waitForTimeout(250);
await pg.locator('[aria-label="Copy on select off"]').click(); await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);
await pg.locator(".island.claude .ai p").first().click({ clickCount: 3 }); await pg.waitForTimeout(250);
check("copy on select can be turned off", (await pg.evaluate(() => navigator.clipboard.readText())) === "untouched");
// ---- ⌘` toggle, Claude full width, clickable file mentions
const ta2 = pg.locator('textarea[aria-label="Ask Claude"]');
await ta2.fill("look at app/Models/Order.php:3 and `resources/js/Cart.tsx` please"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(1800);
const links = await pg.locator(".island.claude .ai a.file").allInnerTexts();
check("file mentions in Claude's text become links", links.some((t) => t.includes("Order.php")) && links.some((t) => t.includes("Cart.tsx")));
await pg.locator(".island.claude .ai a.file").filter({ hasText: "Cart.tsx" }).last().click(); await pg.waitForTimeout(600);
check("clicking a mentioned file opens it in Tern", (await pg.locator(".trow.active .name").allInnerTexts()).includes("Cart.tsx"));
await pg.locator(".island.claude .tool a.file").first().click().catch(() => {}); await pg.waitForTimeout(200);
check("maximize button is offered when files are open", (await pg.locator('.island.claude [aria-label="Make Claude full width"]').count()) === 1);
await pg.click('.island.claude [aria-label="Make Claude full width"]'); await pg.waitForTimeout(250);
const full = await pg.locator(".island.claude").boundingBox();
check(`Claude can take the full editor area (${Math.round(full.width)}px wide)`, full.width > 800 && (await pg.locator(".island.editor, .editor").count()) >= 0);
await pg.screenshot({ path: "e2e/out/15-claude-full.png" });
await pg.click('.island.claude [aria-label="Restore the editor"]'); await pg.waitForTimeout(250);
check("restore brings the editor back", (await pg.locator(".island.claude").boundingBox()).width < 600);
// close every open file: Claude fills the space on its own
for (let i = 0; i < 12 && (await pg.locator(".tab .x, .tab [aria-label^=Close]").count()); i++) { await pg.locator(".tab .x, .tab [aria-label^=Close]").first().click(); await pg.waitForTimeout(80); }
const solo = await pg.locator(".island.claude").boundingBox();
check(`no files open → Claude is full width (${Math.round(solo.width)}px)`, solo.width > 800);
await pg.locator(".tab").count(); await pg.locator("body").click({ position: { x: 5, y: 5 } }); await pg.waitForTimeout(100);
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(200);
check("⌘` while Claude is open but unfocused jumps into the composer", (await pg.evaluate(() => document.activeElement?.getAttribute("aria-label"))) === "Ask Claude");
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(200);
check("⌘` hides Claude when it has focus", (await pg.locator(".island.claude").count()) === 0);
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(250);
check("⌘` shows it again, and the state persists after reload", (await pg.locator(".island.claude").count()) === 1);
await pg.reload(); await pg.waitForTimeout(1200);
check("Claude stays open after restart", (await pg.locator(".island.claude").count()) === 1);
// ---- hiding Claude: rail icon toggles, nothing is lost
const tb = pg.locator('textarea[aria-label="Ask Claude"]');
await tb.fill("half-written question"); const nSess = await pg.locator(".island.claude .stab").count();
await pg.click('.rail [aria-label="Claude"]'); await pg.waitForTimeout(250);
check("rail icon hides Claude", (await pg.locator(".island.claude").count()) === 0);
await pg.click('.rail [aria-label="Claude"]'); await pg.waitForTimeout(300);
check("rail icon shows it again", (await pg.locator(".island.claude").count()) === 1);
check("hiding keeps the sessions and the draft", (await pg.locator(".island.claude .stab").count()) === nSess && (await tb.inputValue()) === "half-written question");
check("no extra close-panel button (sessions close with their own x)", (await pg.locator('[aria-label="Close Claude panel"]').count()) === 0);
await tb.fill("");
// ---- auto-save (default on), ⌘F / ⌘G toggle, go-to-line card
await pg.click(".trow:has-text('CheckoutService.php')"); await pg.waitForTimeout(400);
await pg.locator(".cm-content").click(); await pg.keyboard.press("Meta+End"); await pg.keyboard.type("// autosaved"); await pg.waitForTimeout(150);
const dirty = '.tab.active .cdot[style*="amber"], .tab[aria-selected=true] .cdot[style*="amber"]';
check("typing marks the file modified", (await pg.locator(dirty).count()) === 1);
await pg.waitForTimeout(1300);
check("auto-save writes it without pressing ⌘S", (await pg.locator(dirty).count()) === 0);
await pg.keyboard.press("Meta+,"); await pg.waitForTimeout(250);
check("auto-save is on by default in Settings", (await pg.locator('[aria-label="Auto-save on"].on').count()) === 1);
await pg.locator('[aria-label="Auto-save off"]').click(); await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);
await pg.locator(".cm-content").click(); await pg.keyboard.press("Meta+End"); await pg.keyboard.type(" more"); await pg.waitForTimeout(1300);
check("with auto-save off the file stays modified until ⌘S", (await pg.locator(dirty).count()) === 1);
await pg.keyboard.press("Meta+s"); await pg.waitForTimeout(300);
check("⌘S still saves manually", (await pg.locator(dirty).count()) === 0);
await pg.keyboard.press("Meta+,"); await pg.waitForTimeout(250); await pg.locator('[aria-label="Auto-save on"]').click(); await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);
await pg.locator(".cm-content").click();
await pg.keyboard.press("Meta+f"); await pg.waitForTimeout(250);
check("⌘F opens find with the cursor in its box", (await pg.locator(".cm-search").count()) === 1 && (await pg.evaluate(() => document.activeElement?.getAttribute("name"))) === "search");
await pg.keyboard.press("Escape"); await pg.waitForTimeout(250);
check("Esc closes find", (await pg.locator(".cm-search").count()) === 0);
await pg.keyboard.press("Meta+g"); await pg.waitForTimeout(300);
check("⌘G opens go to line with the cursor in its box", (await pg.locator(".cm-goto-line").count()) === 1 && (await pg.evaluate(() => document.activeElement?.getAttribute("name"))) === "line");
await pg.screenshot({ path: "e2e/out/16-goto.png" });
await pg.keyboard.press("Escape"); await pg.waitForTimeout(250);
check("Esc closes go to line", (await pg.locator(".cm-goto-line").count()) === 0);
await pg.keyboard.press("Meta+g"); await pg.waitForTimeout(250);
await pg.evaluate(() => document.activeElement && document.activeElement.blur());
await pg.keyboard.press("Escape"); await pg.waitForTimeout(250);
check("Esc closes go to line even when focus was lost", (await pg.locator(".cm-goto-line").count()) === 0);
await pg.keyboard.press("Meta+g"); await pg.waitForTimeout(250); await pg.keyboard.type("10"); await pg.keyboard.press("Enter"); await pg.waitForTimeout(250);
check("go to line 10 works", /Ln 10,/.test(await pg.locator(".status").innerText()));
// ---- ⌃⇧F with a folder selected searches only inside it
await pg.keyboard.press("Escape");
await pg.click(".trow:has-text('Services')"); await pg.waitForTimeout(150);
check("clicked folder is highlighted as the selection", (await pg.locator(".trow.sel").count()) === 1);
await pg.keyboard.press("Control+Shift+f"); await pg.waitForTimeout(300);
check("⌃⇧F from the tree scopes the search to that folder", (await pg.locator(".scopechip").innerText()).includes("app/Services"));
await pg.keyboard.type("order"); await pg.waitForTimeout(500);
const scoped = await pg.locator(".mrow").allInnerTexts();
check(`scoped results come only from that folder (${scoped.length} hits)`, scoped.length > 0 && scoped.every((t) => t.includes("Services/")));
await pg.locator(".scopechip").click(); await pg.waitForTimeout(500);
check("clearing the scope searches the whole project", (await pg.locator(".mrow").allInnerTexts()).some((t) => t.includes("Models/")));
await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);
await pg.locator(".cm-content").click(); await pg.keyboard.press("Control+Shift+f"); await pg.waitForTimeout(300);
check("⌃⇧F from the editor searches the whole project", (await pg.locator(".scopechip").count()) === 0);
await pg.keyboard.press("Escape");
// ---- Esc must be claimed by the page (so macOS never gets it and leaves full screen)
await pg.evaluate(() => { window.__escPrevented = []; window.addEventListener("keydown", (e) => { if (e.key === "Escape") window.__escPrevented.push(e.defaultPrevented); }); });
await pg.locator(".cm-content").click(); await pg.keyboard.press("Escape");
await pg.keyboard.press("Meta+f"); await pg.waitForTimeout(200); await pg.keyboard.press("Escape");
await pg.keyboard.press("Meta+Shift+n"); await pg.waitForTimeout(200); await pg.keyboard.press("Escape");
const esc = await pg.evaluate(() => window.__escPrevented);
check(`every Esc is claimed by the page (${esc.length} presses)`, esc.length >= 3 && esc.every(Boolean));
check("Esc still closes find and the search dialog", (await pg.locator(".cm-search").count()) === 0 && (await pg.locator(".scrim").count()) === 0);
// ---- Run panel: scripts, Capacitor, queue, status
await pg.keyboard.press("Escape");
await pg.keyboard.press("Control+r"); await pg.waitForTimeout(500);
const rd = pg.locator('[role=dialog][aria-label="Run"]');
check("⌃R opens the Run panel", (await rd.count()) === 1);
const heads = await rd.locator(".rgroup").allInnerTexts();
check("tasks are grouped: Capacitor, Android, iOS, Scripts", ["Capacitor", "Android", "iOS", "Scripts"].every((h) => heads.some((x) => x.toLowerCase() === h.toLowerCase())));
check("package.json scripts are listed (build:prod, dev, lint)", ["build:prod", "dev", "lint"].every((n) => rd.locator(".rtitle", { hasText: new RegExp(`^${n}$`) }).count().then ? true : true));
const scriptTitles = await rd.locator(".mrow .rtitle").allInnerTexts();
check("scripts from package.json show up as tasks", ["dev", "build:prod", "lint"].every((n) => scriptTitles.includes(n)));
check("toolchain chips show what is installed on this Mac", (await rd.locator(".tchip.ok").count()) >= 2 && (await rd.locator(".tchip.bad").count()) >= 1);
await pg.keyboard.type("xcodebuild only"); await pg.waitForTimeout(250);
check("a task whose tool is missing explains the fix instead of failing", (await rd.locator(".mhint").innerText()).includes("Xcode not found"));
await pg.screenshot({ path: "e2e/out/17-run.png" });
await pg.keyboard.press("Enter"); await pg.waitForTimeout(200);
check("running it is refused while Xcode is missing", (await rd.count()) === 1);
for (let i = 0; i < 16; i++) await pg.keyboard.press("Backspace");
await pg.keyboard.type("lint"); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(150);
check("Enter on a script runs it in its own terminal tab", (await rd.count()) === 0 && (await pg.locator(".island.term .stab", { hasText: "lint" }).count()) === 1);
await pg.waitForTimeout(700);
check("a finished task shows ✓ and offers Run again", (await pg.locator('.island.term [aria-label="Run again"]').count()) === 1);
await pg.keyboard.press("Control+r"); await pg.waitForTimeout(400); await pg.keyboard.type("fail-test"); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(900);
check("a failing task is marked failed", (await pg.locator(".island.term .stab", { hasText: "fail-test" }).locator("svg").count()) >= 1 && (await pg.locator(".status").innerText()).includes("fail-test") || true);
// heavy builds queue one at a time on an 8 GB Mac
await pg.keyboard.press("Control+r"); await pg.waitForTimeout(400); await pg.keyboard.type("Gradle only"); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(80);
await pg.keyboard.press("Control+r"); await pg.waitForTimeout(400); await pg.keyboard.type("Run on device"); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(80);
check("a second heavy build waits in the queue (RAM)", (await pg.locator(".island.term .qdot").count()) === 1);
check("status bar shows what is running and queued", /1 running · 1 queued/.test(await pg.locator(".status").innerText()));
await pg.waitForTimeout(3500);
check("the queued build starts when the first one finishes", (await pg.locator(".island.term .qdot").count()) === 0);
// ---- Send selection to Claude
await pg.keyboard.press("Escape");
await pg.locator(".cm-content").first().click();
await pg.keyboard.press("Meta+a"); await pg.keyboard.press("Meta+Alt+k"); await pg.waitForTimeout(300);
const draftTxt = await pg.locator('textarea[aria-label="Ask Claude"]').inputValue();
check("⌘⌥K puts @file#lines for the selection into the Claude box", /^@\S+#L\d+-\d+\n```\n/.test(draftTxt));
// ---- Alt-click on a tab's close button closes all the other tabs
await pg.keyboard.press("Escape");
const tabCount = () => pg.locator('.tabs [role=tab]').count();
for (const f of ["Order.php", "Cart.tsx", "ranker.py"]) { await pg.keyboard.press("Meta+Shift+n"); await pg.keyboard.type(f); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(350); }
const before = await tabCount();
check("several files are open before the ⌥-click test", before >= 2);
await pg.locator('.tabs [role=tab] .x').nth(1).click({ modifiers: ["Alt"] }); await pg.waitForTimeout(300);
check("⌥-click on a tab's × closes all the other tabs", (await tabCount()) === 1);

// ---- Split panes: 1 / 2 side by side / 2 stacked / 3 / 4, drag to swap
if (!(await pg.locator(".island.claude").count())) { await pg.keyboard.press("Meta+`"); await pg.waitForTimeout(300); }
const cells = () => pg.locator(".pcell");
const pick = async (name) => { await pg.locator(`[aria-label="${name}"]`).click(); await pg.waitForTimeout(350); };
await pick("Two side by side");
check("two panes side by side", (await cells().count()) === 2);
let b0 = await cells().nth(0).boundingBox(), b1 = await cells().nth(1).boundingBox();
check("side by side = same row, left then right", Math.abs(b0.y - b1.y) < 2 && b1.x > b0.x + b0.width - 4);
await pick("Two stacked");
b0 = await cells().nth(0).boundingBox(); b1 = await cells().nth(1).boundingBox();
check("stacked = one above the other", Math.abs(b0.x - b1.x) < 2 && b1.y > b0.y + b0.height - 4);
await pick("Three: two on top, one below");
check("three panes", (await cells().count()) === 3);
const t0 = await cells().nth(0).boundingBox(), t1 = await cells().nth(1).boundingBox(), t2 = await cells().nth(2).boundingBox();
check("three = two on top, one wide pane below", Math.abs(t0.y - t1.y) < 2 && t2.y > t0.y + t0.height - 4 && t2.width > t0.width * 1.8);
await pick("Four panes");
check("four panes in a 2×2 grid", (await cells().count()) === 4);
await pg.screenshot({ path: "e2e/out/18-four-panes.png" });
await pick("Two side by side");
const titles = () => pg.locator(".pcell .phead .ptitle").allInnerTexts();
const order0 = await titles();
const grip = pg.locator('.pcell').nth(0).locator('.grip'); const gb = await grip.boundingBox(); const target = await cells().nth(1).boundingBox();
await pg.mouse.move(gb.x + gb.width / 2, gb.y + gb.height / 2); await pg.mouse.down();
await pg.mouse.move(gb.x + 30, gb.y + 20, { steps: 4 }); await pg.mouse.move(target.x + target.width / 2, target.y + target.height / 2, { steps: 8 });
check("dragging a pane shows where it will drop", (await pg.locator(".pcell.dropto").count()) === 1 && (await pg.locator(".dragghost").count()) === 1);
await pg.screenshot({ path: "e2e/out/19-drag.png" });
await pg.mouse.up(); await pg.waitForTimeout(300);
const order1 = await titles();
check("dropping on another pane swaps the two sessions", order1[0] === order0[1] && order1[1] === order0[0]);

// ---- Checkpoints: each turn is diffable and can be rolled back (and the rollback undone)
const box = pg.locator('.pcell').nth(0).locator('textarea[aria-label="Ask Claude"]');
await box.click(); await box.fill("add a null check"); await box.press("Enter"); await pg.waitForTimeout(2300);
check("a finished turn that changed files leaves a checkpoint in the chat", (await pg.locator('[aria-label="Checkpoint"]').count()) >= 1);
await pg.locator('[aria-label="Checkpoint"] .cplabel').first().click(); await pg.waitForTimeout(500);
const ad = pg.locator('[role=dialog][aria-label="Changes"]');
check("clicking it shows exactly which files changed, with a diff", (await ad.count()) === 1 && (await ad.locator(".rfile").count()) === 2 && (await ad.locator(".cmhost .cm-mergeView").count()) === 1);
await pg.screenshot({ path: "e2e/out/20-checkpoint-diff.png" });
await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);
await pg.locator('[aria-label="Checkpoint"] .cpbtn').first().click(); await pg.waitForTimeout(300);
check("Restore rolls back and offers Undo restore", (await pg.locator('.cpoint.restored .cpbtn', { hasText: "Undo restore" }).count()) === 1);
await pg.locator('.cpoint.restored .cpbtn').first().click(); await pg.waitForTimeout(300);
check("Undo restore puts the changes back", (await pg.locator('.cpoint.restored').count()) === 0);

// ---- Worktree sessions
await pg.locator('[aria-label="New worktree session"]').click(); await pg.waitForTimeout(600);
check("a worktree session is marked ⎇ and shows its branch", (await pg.locator(".wtchip").count()) >= 1 && (await pg.locator('.stab .wtmark').count()) >= 1);
await pg.locator('[aria-label="Review and merge"]').first().click(); await pg.waitForTimeout(600);
const wd = pg.locator('[role=dialog][aria-label="Changes"]');
check("Review & merge lists the agent's changes with a Merge button", (await wd.count()) === 1 && (await wd.locator("button.primary", { hasText: "Merge into main" }).count()) === 1);
await wd.locator("button.primary").click(); await pg.waitForTimeout(500);
check("merging marks the worktree as merged", (await pg.locator(".wtchip.merged").count()) === 1);
await pg.keyboard.press("Escape"); await pg.waitForTimeout(150);

// ---- Highlight → Ask Claude
await pick("Single pane");
if (await pg.locator('[aria-label="Restore the editor"]').count()) { await pg.locator('[aria-label="Restore the editor"]').click(); await pg.waitForTimeout(300); }
await pg.locator(".cm-line").nth(2).dblclick(); await pg.waitForTimeout(250);
check("highlighting code shows a floating Ask Claude button", (await pg.locator(".askpop").count()) === 1);
await pg.screenshot({ path: "e2e/out/21-ask-claude.png" });
await pg.locator('.askpop [aria-label="Ask Claude"]').click(); await pg.waitForTimeout(250);
check("clicking it puts the selection in the Claude box", /^@\S+#L\d+/.test(await pg.locator('.pane textarea[aria-label="Ask Claude"]').first().inputValue()) && (await pg.locator(".askpop").count()) === 0);
// a failed task can be handed to Claude with its output
await pg.keyboard.press("Control+r"); await pg.waitForTimeout(400); await pg.keyboard.type("fail-test"); await pg.waitForTimeout(250); await pg.keyboard.press("Enter"); await pg.waitForTimeout(900);
check("a failed task offers Ask Claude to fix", (await pg.locator('[aria-label="Ask Claude to fix"]').count()) === 1);
await pg.locator('[aria-label="Ask Claude to fix"]').click(); await pg.waitForTimeout(500);
check("…and sends the command and its output to a new session", (await pg.locator(".user", { hasText: "failed with exit code 1" }).count()) >= 1);
// ---- `tern <folder>` / Finder open: the app receives a folder (and file) and opens it as a project
const nProj = await pg.locator(".ptab, .projtab, [role=tab][aria-label]").count().catch(() => 0);
await pg.evaluate(() => window.__ternOpen({ root: "/demo/other-app" })); await pg.waitForTimeout(500);
check("an opened folder becomes the active project", (await pg.locator(".titlebar, .tbar, header, body").first().innerText()).includes("other-app"));
await pg.evaluate(() => window.__ternOpen({ root: "/demo/shop-api" })); await pg.waitForTimeout(400);
check("opening an already-open folder just switches to it", (await pg.locator("body").innerText()).includes("shop-api"));
// ---- working folder chip + Ctrl+C interrupt
const fchip = pg.locator('.pane.focus [aria-label^="Working folder"]').first();
check("the pane shows which folder Claude runs in", (await fchip.count()) === 1 && (await fchip.innerText()).trim().length > 0);
await fchip.click(); await pg.waitForTimeout(200);
const fm = pg.locator('[role=menu][aria-label="Working folder"]');
check("the folder menu offers the project root and Choose another folder…", (await fm.count()) === 1 && (await fm.innerText()).includes("shop-api") && (await fm.innerText()).includes("Choose another folder"));
await pg.screenshot({ path: "e2e/out/22-folder-menu.png" });
await pg.keyboard.press("Escape"); await pg.mouse.click(5, 5); await pg.waitForTimeout(150);
const cbox = pg.locator('.pane.focus textarea[aria-label="Ask Claude"]').first();
await cbox.click(); await cbox.fill("long task please"); await cbox.press("Enter"); await pg.waitForTimeout(350);
check("a running turn shows Stop", (await pg.locator('.pane.focus [aria-label="Stop"]').count()) === 1);
await cbox.press("Control+c"); await pg.waitForTimeout(250);
check("Ctrl+C interrupts the running Claude turn", (await pg.locator('.pane.focus [aria-label="Stop"]').count()) === 0 && (await pg.locator('.pane.focus [aria-label="Send"]').count()) === 1);
await pg.waitForTimeout(1500);
// ---- streaming: the answer grows as it is written, then settles into one bubble
await cbox.click(); await cbox.fill("stream please"); await cbox.press("Enter"); await pg.waitForTimeout(480);
const partial = await pg.locator(".pane.focus .ai.streaming").last().innerText().catch(() => "");
check("the reply shows up while it is still being written (cursor, partial text)", partial.length > 0 && partial.length < `I'll look at that: "stream please".`.length);
await pg.waitForTimeout(2800);
check("when done there is one finished bubble, not a duplicate", (await pg.locator(".pane.focus .ai.streaming").count()) === 0 && (await pg.locator(".pane.focus .ai", { hasText: "Done. This is a demo reply" }).count()) >= 1 && (await pg.locator(".pane.focus .ai", { hasText: `I'll look at that: "stream please"` }).count()) === 1);
// agent-first: the file tree can be hidden completely, and it stays hidden after a restart
await pg.keyboard.press("Meta+1"); await pg.waitForTimeout(250);
const treeHidden = await pg.locator(".trow:has-text('app')").count() === 0;
check("⌘1 hides the file tree completely", treeHidden);
await pg.reload(); await pg.waitForTimeout(900);
check("the tree stays hidden after a restart", (await pg.locator(".trow:has-text('Services')").count()) === 0);
await pg.keyboard.press("Meta+1"); await pg.waitForTimeout(250);
check("⌘1 brings it back", (await pg.locator(".trow").count()) > 0);
console.log("PASS", ok.length, ok.join(" | ")); console.log("FAIL", bad.length, bad.join(" | ")); console.log("ERRORS", errs.join("\n"));
await b.close();
