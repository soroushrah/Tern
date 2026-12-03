// Parses `claude -p --output-format stream-json` lines into UI messages.
export type Msg =
  | { kind: "user"; text: string }
  | { kind: "text"; text: string; streaming?: boolean }
  | { kind: "tool"; id: string; name: string; summary: string; diff?: { del: string; add: string }; state: "run" | "done" | "err" }
  | { kind: "error"; text: string }
  | { kind: "checkpoint"; before: string; after: string; files: { path: string; code: string }[]; restored?: boolean; safety?: string };

export interface ParseResult { cliId?: string; msgs: Msg[]; toolDone: { id: string; err: boolean }[]; touched: string[]; finished?: { error: boolean }; usage?: { cost: number; ms: number }; partial?: { start?: boolean; text?: string } }

const rel = (p: string, root: string) => (p.startsWith(root + "/") ? p.slice(root.length + 1) : p);
const firstLine = (s: string, n = 90) => (s.split("\n")[0] ?? "").slice(0, n);

export function summarize(name: string, input: Record<string, unknown>, root: string): { summary: string; diff?: { del: string; add: string }; file?: string } {
  const fp = typeof input.file_path === "string" ? input.file_path : undefined;
  switch (name) {
    case "Read": return { summary: rel(fp ?? "", root) };
    case "Write": return { summary: rel(fp ?? "", root), file: fp };
    case "Edit": case "MultiEdit": case "NotebookEdit":
      return { summary: rel(fp ?? "", root), file: fp, diff: typeof input.old_string === "string" ? { del: firstLine(String(input.old_string)), add: firstLine(String(input.new_string ?? "")) } : undefined };
    case "Bash": return { summary: firstLine(String(input.command ?? ""), 120) };
    case "Grep": case "Glob": return { summary: String(input.pattern ?? "") };
    case "WebFetch": return { summary: String(input.url ?? "") };
    case "Task": case "Agent": return { summary: String(input.description ?? "") };
    default: return { summary: firstLine(JSON.stringify(input), 100) };
  }
}

export function parseLine(line: string, root: string): ParseResult {
  const out: ParseResult = { msgs: [], toolDone: [], touched: [] };
  let j: any;
  try { j = JSON.parse(line); } catch { return out; }
  if (j.type === "system" && j.subtype === "init" && j.session_id) out.cliId = j.session_id;
  if (j.type === "assistant") {
    for (const b of j.message?.content ?? []) {
      if (b.type === "text" && b.text?.trim()) out.msgs.push({ kind: "text", text: b.text });
      if (b.type === "tool_use") {
        const s = summarize(b.name, b.input ?? {}, root);
        if (s.file) out.touched.push(s.file);
        out.msgs.push({ kind: "tool", id: b.id, name: b.name, summary: s.summary, diff: s.diff, state: "run" });
      }
    }
  }
  if (j.type === "stream_event") { // partial output (claude --include-partial-messages): text as it is written
    const e = j.event ?? {};
    if (e.type === "content_block_start" && e.content_block?.type === "text") out.partial = { start: true };
    else if (e.type === "content_block_delta" && e.delta?.type === "text_delta" && e.delta.text) out.partial = { text: String(e.delta.text) };
    return out;
  }
  if (j.type === "user") {
    for (const b of j.message?.content ?? []) if (b.type === "tool_result") out.toolDone.push({ id: b.tool_use_id, err: !!b.is_error });
  }
  if (j.type === "result") {
    out.cliId = j.session_id ?? out.cliId;
    out.finished = { error: !!j.is_error };
    if (typeof j.total_cost_usd === "number") out.usage = { cost: j.total_cost_usd, ms: Number(j.duration_ms) || 0 };
    if (j.is_error && j.result) out.msgs.push({ kind: "error", text: String(j.result) });
  }
  return out;
}

/** Rebuild chat messages from a Claude Code transcript (~/.claude/projects/.../<id>.jsonl) so /resume shows history. */
export function msgsFromTranscript(lines: string[], root: string): Msg[] {
  const msgs: Msg[] = [];
  const done = new Map<string, boolean>();
  for (const line of lines) {
    let j: any; try { j = JSON.parse(line); } catch { continue; }
    if (j.isSidechain) continue;
    if (j.type === "user") {
      const c = j.message?.content;
      if (Array.isArray(c)) for (const b of c) if (b.type === "tool_result") done.set(b.tool_use_id, !!b.is_error);
      if (j.isMeta) continue;
      const text = typeof c === "string" ? c : Array.isArray(c) ? c.filter((b: any) => b.type === "text").map((b: any) => b.text).join("\n") : "";
      if (text.trim() && !text.trimStart().startsWith("<")) msgs.push({ kind: "user", text: text.trim() });
    } else if (j.type === "assistant") msgs.push(...parseLine(line, root).msgs);
  }
  return msgs.map((m) => (m.kind === "tool" ? { ...m, state: done.get(m.id) ? "err" : "done" } : m));
}
