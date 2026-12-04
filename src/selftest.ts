import { invoke } from "@tauri-apps/api/core";
import { api, inTauri } from "./lib/api";
import { useStore, docs, wireClaude } from "./lib/store";
import { useLsp, statusKey } from "./lib/lsp";

type R = { name: string; ok: boolean; detail?: string };
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function until(f: () => boolean | Promise<boolean>, ms: number) { const t = Date.now(); while (Date.now() - t < ms) { if (await f()) return true; await sleep(150); } return false; }

/** Runs inside the real native window (real WKWebView + real Rust backend) when TERN_SELFTEST is set. */
export async function maybeSelfTest() {
  if (!inTauri) return;
  const root = await invoke<string | null>("selftest_config");
  if (!root) return;
  const out: R[] = [];
  const t = async (name: string, f: () => Promise<boolean | string>) => {
    try { const r = await f(); out.push({ name, ok: r === true || (typeof r === "string" && r.startsWith("ok")), detail: typeof r === "string" ? r : undefined }); }
    catch (e) { out.push({ name, ok: false, detail: String(e) }); }
  };
  const st = () => useStore.getState();
  const proj = () => st().projects.find((p) => p.root === root)!;
  await wireClaude();

  await t("open project (real fs + git)", async () => { await st().addProject(root); await sleep(500); const p = proj(); return !!p && (p.dirs[root]?.length ?? 0) > 0 && p.branch ? `ok branch=${p.branch} entries=${p.dirs[root].length}` : `no tree/branch: ${JSON.stringify(p?.branch)}`; });
  await t("git status sees the modified file", async () => { await st().refreshGit(); return Object.values(proj().git).includes("M") ? "ok " + JSON.stringify(proj().git) : "git=" + JSON.stringify(proj().git); });
  await t("file search + symbol index + text search", async () => {
    const f = await api.searchFiles(root); const s = await api.indexSymbols(root); const x = await api.searchText(root, "payment");
    return f.length >= 2 && s.some((y) => y.name === "CheckoutService") && x.length > 0 ? `ok files=${f.length} symbols=${s.length} hits=${x.length}` : `files=${f.length} sym=${s.length} hits=${x.length}`;
  });
  await t("open PHP file builds an editor state", async () => { await st().openFile(`${root}/app/Services/CheckoutService.php`); return docs.has(`${root}/app/Services/CheckoutService.php`) && proj().active?.endsWith("CheckoutService.php") ? "ok" : "not opened"; });
  await t("real JetBrains keymap loaded (⌘N class, ⌘⇧N file, ⌃⇧F find in files)", async () => { await st().loadKeymap(); const k = st().keymap.find((a) => a.id === "GotoClass")?.keys; const n = st().keymapSource; return n.includes("PhpStorm") && k?.includes("meta+n") && st().keymap.find((a) => a.id === "GotoFile")?.keys.includes("meta+shift+n") && st().keymap.find((a) => a.id === "FindInPath")?.keys.includes("ctrl+shift+f") ? `ok ${n}; GotoClass=${k}` : `source=${n} GotoClass=${k}`; });
  await t("PHP language server (Intelephense) starts for the file", async () => {
    const key = statusKey(root, "php");
    const ok = await until(() => useLsp.getState()[key]?.state === "running", 30000);
    return ok ? "ok running" : "state=" + JSON.stringify(useLsp.getState()[key]);
  });
  await t("terminal runs a real shell in the project", async () => {
    let seen = ""; const un = await api.onTerm((e) => { if (e.id === "selftest" && e.data) seen += atob(e.data); });
    await api.termOpen("selftest", root, 80, 24); await sleep(800); await api.termWrite("selftest", "echo native-$((6*7))\n");
    const ok = await until(() => seen.includes("native-42"), 8000); un(); await api.termClose("selftest");
    return ok ? "ok" : "output: " + seen.slice(-120);
  });
  await t("default formatters resolve (PHP Pint, JS Prettier, Python ruff, Rust rustfmt)", async () => {
    const got: Record<string, string | null> = {};
    for (const f of ["app/Services/CheckoutService.php", "a.js", "a.py", "a.rs"]) got[f.split(".").pop()!] = await api.formatterName(root, `${root}/${f}`);
    const missing = Object.entries(got).filter(([, v]) => !v).map(([k]) => k);
    if (missing.length) throw new Error("no formatter for " + missing.join(", "));
    return "ok " + JSON.stringify(got);
  });
  await t("real Claude session answers through the real CLI", async () => {
    const sid = st().newSession();
    await st().send("Reply with exactly the single word: pong");
    const ok = await until(() => { const s = proj().sessions.find((x) => x.id === sid); return !!s && (s.status === "done" || s.status === "error"); }, 90000);
    const s = proj().sessions.find((x) => x.id === sid)!;
    const text = s.msgs.filter((m) => m.kind === "text").map((m) => (m as { text: string }).text).join(" ");
    return ok && s.status === "done" && /pong/i.test(text) ? `ok reply="${text.slice(0, 40)}" cliId=${s.cliId?.slice(0, 8)}` : `status=${s.status} msgs=${JSON.stringify(s.msgs).slice(0, 300)}`;
  });
  await t("real Claude asks permission through the control protocol, then continues on the same process", async () => {
    const sid = proj().sessions[proj().sessions.length - 1].id; const cli = proj().sessions.find((x) => x.id === sid)!.cliId;
    const t0 = proj().sessions.find((x) => x.id === sid)!.turns;
    await st().send("Use the Write tool to create the file /tmp/tern-selftest-perm.txt containing the text hi. Then reply with exactly: tern-perm-ok");
    const asked = await until(() => { const s = proj().sessions.find((x) => x.id === sid)!; return s.status === "waiting" || ((s.status === "done" || s.status === "error") && s.turns > t0); }, 90000);
    let s = proj().sessions.find((x) => x.id === sid)!;
    const card = s.msgs.find((m) => m.kind === "perm" && m.state === "pending") as { id: string } | undefined;
    if (!asked || !card) return `no permission card; status=${s.status} msgs=${JSON.stringify(s.msgs).slice(0, 300)}`;
    let fin = false; let pending: { id: string } | undefined = card;
    for (let k = 0; k < 4 && !fin; k++) { // Claude may ask more than once (e.g. a mkdir before the write): allow each
      if (pending) await st().answerCard(sid, pending.id, { decision: "allow" });
      fin = await until(() => { const x = proj().sessions.find((y) => y.id === sid)!; return ((x.status === "done" || x.status === "error") && x.turns > t0) || x.msgs.some((m) => m.kind === "perm" && m.state === "pending"); }, 90000);
      const x = proj().sessions.find((y) => y.id === sid)!; pending = x.msgs.find((m) => m.kind === "perm" && m.state === "pending") as { id: string } | undefined; fin = !pending && (x.status === "done" || x.status === "error");
    }
    s = proj().sessions.find((x) => x.id === sid)!;
    const text = s.msgs.filter((m) => m.kind === "text").map((m) => (m as { text: string }).text).join(" ");
    return fin && s.status === "done" && /tern-perm-ok/.test(text) && s.cliId === cli ? `ok session kept (${s.cliId?.slice(0, 8)}), turns=${s.turns}, cost=$${s.cost.toFixed(3)}` : `status=${s.status} cliId=${s.cliId} vs ${cli} text=${text.slice(0, 120)}`;
  });
  await t("Claude control channel answers (models, context, MCP) from the real CLI", async () => {
    const sid = proj().sessions[proj().sessions.length - 1].id; const { ctl } = await import("./lib/store");
    const m = await ctl(sid, "list_models"); const c = await ctl(sid, "get_context_usage"); const u = await ctl(sid, "get_usage");
    return Array.isArray(m.models) && m.models.length > 0 && c.maxTokens > 0 && u.session ? `ok ${m.models.length} models, context ${c.totalTokens}/${c.maxTokens}` : JSON.stringify({ m, c }).slice(0, 200);
  });
  await t("voice input: the webview exposes a speech engine", async () => {
    const w = window as unknown as { SpeechRecognition?: unknown; webkitSpeechRecognition?: unknown };
    return w.SpeechRecognition || w.webkitSpeechRecognition ? "ok speech recognition available" : "NOT available in this WKWebView — the mic button falls back to macOS Dictation (Fn Fn)";
  });
  await t("chat: a drag started in the empty margin selects from that line, not the whole chat (WKWebView)", async () => {
    useStore.setState({ showClaude: true }); await sleep(600);
    const pane = document.querySelector<HTMLElement>(".pane.focus") ?? document.querySelector<HTMLElement>(".pane"); const stream = pane?.querySelector<HTMLElement>(".stream");
    const ai = stream ? Array.from(stream.querySelectorAll<HTMLElement>(".ai")).pop() : undefined;
    if (!pane || !stream || !ai) return "no chat with a reply on screen";
    ai.scrollIntoView({ block: "center" }); await sleep(200);
    const sr = stream.getBoundingClientRect(), ar = ai.getBoundingClientRect(); const y = ar.top + Math.min(10, ar.height / 2);
    const fire = (type: string, x: number, yy: number, tgt: EventTarget) => tgt.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, clientX: x, clientY: yy, button: 0, buttons: type === "mouseup" ? 0 : 1, detail: 1 }));
    window.getSelection()?.removeAllRanges();
    fire("mousedown", sr.left + 3, y, document.elementFromPoint(sr.left + 3, y) ?? stream);
    fire("mousemove", sr.left + 260, y + 2, window); fire("mouseup", sr.left + 260, y + 2, window);
    const sel = window.getSelection()?.toString() ?? ""; const all = stream.innerText.length;
    window.getSelection()?.removeAllRanges();
    return sel.length > 0 && sel.length < all / 2 ? `ok selected ${sel.length} of ${all} chars: "${sel.slice(0, 30)}"` : `selected ${sel.length} of ${all}`;
  });
  await invoke("selftest_report", { report: JSON.stringify(out, null, 2) });
}
