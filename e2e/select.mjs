// Selecting chat text on a wide screen, in WebKit (the engine of Tern's WKWebView): a drag that starts in the empty
// space beside the centred column, between messages or beside cards selects from the nearest line, never from the top.
import { webkit } from "playwright-core";
const b = await webkit.launch({ headless: true });
const pg = await (await b.newContext({ viewport: { width: 2560, height: 1300 } })).newPage();
const errs = []; pg.on("pageerror", (e) => errs.push("PAGEERR " + e.message));
const ok = [], bad = []; const check = (n, c) => (c ? ok : bad).push(n);
await pg.addInitScript(() => { const k = "tern.settings.v1"; const s = JSON.parse(localStorage.getItem(k) || "{}"); if (!s.claudeEngine) localStorage.setItem(k, JSON.stringify({ ...s, claudeEngine: "stream" })); }); // these tests cover the Stream engine
await pg.goto("http://localhost:1420/"); await pg.waitForTimeout(400);
await pg.click('[aria-label="Open folder"]'); await pg.waitForTimeout(500);
await pg.keyboard.press("Meta+Backquote"); await pg.waitForTimeout(300);
const box = pg.locator('textarea[aria-label="Ask Claude"]').first();
const say = async (t, w) => { await box.click(); await box.fill(t); await box.press("Enter"); await pg.waitForTimeout(w); };
await say("hello there", 2000); await say("decide the commission columns", 1500); await say("show a table", 1500); await say("give me a long reply", 4500);
// the replies must have finished (text still streaming in moves under the mouse)
await pg.waitForFunction(() => !document.querySelector('.pane.focus [aria-label="Stop"]'), null, { timeout: 30000 }); await pg.waitForTimeout(500);
const stream = pg.locator(".pane.focus .stream"); const st = await stream.boundingBox();
const drag = async (x0, y0, x1, y1) => {
  await pg.evaluate(() => window.getSelection().removeAllRanges());
  await pg.mouse.move(x0, y0); await pg.mouse.down(); await pg.mouse.move(x1, y1, { steps: 4 }); await pg.mouse.up();
  return pg.evaluate(() => { const s = window.getSelection(); const rr = s.rangeCount ? [...s.getRangeAt(0).getClientRects()].filter((x) => x.height > 0) : [];
    return { text: s.toString(), top: Math.min(...rr.map((x) => x.top)), bottom: Math.max(...rr.map((x) => x.bottom)) }; });
};
// (each drag ends inside the chat: below it, the chat scrolls on purpose)
// sweep the whole visible chat at three scroll positions, from both margins and from just beside the column
let worst = 0, n = 0;
for (const f of [0, 0.5, 1]) {
  await pg.evaluate((f) => { const s = document.querySelector(".pane.focus .stream"); s.scrollTop = (s.scrollHeight - s.clientHeight) * f; }, f); await pg.waitForTimeout(150);
  for (const x of [st.x + 6, st.x + 500, st.x + st.width - 40]) for (let y = st.y + 10; y < st.y + st.height - 60; y += 24) {
    const r = await drag(x, y, x, y + 30); n++; if (r.text) worst = Math.max(worst, y - r.top, r.bottom - (y + 30));
  }
}
check(`${n} drags from empty space select only the lines near the mouse (worst overshoot ${Math.round(worst)}px)`, worst < 120);
// a press left of a paragraph starts at its first character; ending right of the next one ends at its last
const p = stream.locator(".ai p", { hasText: "Paragraph 30:" }); await p.scrollIntoViewIfNeeded(); const pb = await p.boundingBox();
const r1 = await drag(st.x + 6, pb.y + pb.height / 2, st.x + st.width - 40, pb.y + pb.height + 30);
check("left margin → right margin selects exactly those lines: " + JSON.stringify(r1.text.slice(0, 40) + "…" + r1.text.slice(-20)), /^Paragraph 30:.*read\.\s+Paragraph 31:.*read\.$/s.test(r1.text));
// pressing on text keeps the browser's own behaviour
const r2 = await drag(pb.x + 2, pb.y + pb.height / 2, pb.x + 120, pb.y + pb.height / 2);
check("a drag on the text itself selects normally", r2.text.startsWith("Paragraph 30") && r2.text.length < 30);
// dragging below the chat scrolls it and keeps extending
await pg.evaluate(() => { document.querySelector(".pane.focus .stream").scrollTop = 0; }); await pg.waitForTimeout(150);
await pg.evaluate(() => window.getSelection().removeAllRanges());
await pg.mouse.move(st.x + 6, st.y + 40); await pg.mouse.down(); await pg.mouse.move(st.x + 6, st.y + st.height + 30, { steps: 4 }); await pg.waitForTimeout(600);
const scrolled = await pg.evaluate(() => document.querySelector(".pane.focus .stream").scrollTop); await pg.mouse.up();
check("dragging below the chat scrolls it (" + scrolled + "px)", scrolled > 100);
check("no page errors", errs.length === 0);
console.log(`\nselect: ${ok.length} passed, ${bad.length} failed`); for (const x of ok) console.log("  ✓ " + x); for (const x of bad) console.log("  ✗ " + x); for (const e of errs) console.log("  ! " + e);
await b.close(); process.exit(bad.length ? 1 : 0);
