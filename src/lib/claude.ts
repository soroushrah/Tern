// Parses `claude -p --input-format stream-json --output-format stream-json --include-partial-messages` lines into events,
// and rebuilds chat messages from a saved transcript. The reducer that applies events to a session is in session.ts.

export interface Usage { input: number; output: number; cacheRead: number; cacheWrite: number; thinking: number }
export const ZERO_USAGE: Usage = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, thinking: 0 };
export interface AgentInfo { taskId?: string; description: string; type: string; status: "running" | "done" | "failed" | "stopped"; tokens: number; tools: number; ms: number; last?: string; background?: boolean }
export interface Question { question: string; header: string; options: { label: string; description?: string; preview?: string }[]; multiSelect: boolean }
export interface Todo { content: string; status: "pending" | "in_progress" | "completed"; activeForm?: string }
export interface McpServer { name: string; status: string }
export interface SessionInfo { version?: string; model?: string; permissionMode?: string; tools: number; mcp: McpServer[]; agents: string[]; skills: string[]; plugins: string[]; slash: string[]; outputStyle?: string }
export interface BgTask { id: string; description: string; kind: string }
export interface Denial { tool: string; input: Record<string, unknown> }

export type ToolState = "run" | "done" | "err" | "stopped";
export type Msg =
  | { kind: "user"; text: string; images?: string[] }
  | { kind: "text"; text: string; streaming?: boolean; open?: boolean }
  | { kind: "thinking"; text: string; streaming?: boolean; open?: boolean; ms?: number; t0?: number }
  | { kind: "tool"; raw?: string; id: string; name: string; summary: string; input?: Record<string, unknown>; diff?: { del: string; add: string }; state: ToolState; result?: string; t0?: number; ms?: number; open?: boolean; agent?: AgentInfo; kids?: Msg[] }
  | { kind: "error"; text: string }
  | { kind: "notice"; text: string }
  | { kind: "perm"; id: string; tool: string; input: Record<string, unknown>; suggestions?: unknown[]; state: "pending" | "allowed" | "denied"; note?: string }
  | { kind: "ask"; id: string; toolUseId?: string; input: Record<string, unknown>; questions: Question[]; state: "pending" | "answered"; answers?: Record<string, string> }
  | { kind: "plan"; id: string; toolUseId?: string; plan: string; state: "pending" | "approved" | "rejected"; feedback?: string }
  | { kind: "turn"; ms: number; cost: number; usage: Usage; turns: number; model?: string }
  | { kind: "checkpoint"; before: string; after: string; files: { path: string; code: string }[]; restored?: boolean; safety?: string };

export type Ev =
  | { t: "init"; sessionId: string; model?: string; info: SessionInfo }
  | { t: "start"; block: "text" | "thinking" | "tool"; id?: string; name?: string }
  | { t: "delta"; block: "text" | "thinking"; text: string }
  | { t: "stop" }
  | { t: "toolInput"; partial: string }
  | { t: "tasks"; tasks: BgTask[] }
  | { t: "blocks"; blocks: Msg[]; parent?: string; ctx?: number; touched: string[]; /** already shown live (CLI engine, through the proxy) */ streamed?: boolean }
  | { t: "results"; items: { id: string; text: string; err: boolean }[]; parent?: string }
  | { t: "agent"; toolUseId: string; patch: Partial<AgentInfo> }
  | { t: "thinkingTokens"; n: number }
  | { t: "status"; status: string | null }
  | { t: "compact"; before?: number }
  | { t: "result"; error: boolean; interrupted: boolean; text: string; cost: number; ms: number; turns: number; usage: Usage; windows: Record<string, number>; denials: Denial[]; model?: string }
  | { t: "rate"; five?: { used: number; resets: number }; week?: { used: number; resets: number } }
  | { t: "perm"; requestId: string; tool: string; input: Record<string, unknown>; toolUseId?: string; suggestions?: unknown[] }
  | { t: "notice"; text: string }
  | { t: "suggest"; text: string }
  | { t: "commands"; names: string[] }
  /** From the CLI engine: Claude started working on its own, a message typed in the CLI itself, the permission mode changed,
   *  the CLI shows a dialog of its own (show its screen), or a slash command was handed to the CLI. */
  | { t: "tern"; what: "busy" | "prompt" | "mode" | "terminal" | "terminal_done" | "slash" | "drop_open" | "cli_waiting"; text?: string; mode?: string }
  /** CLI engine: how full the context is, from the CLI's status line */
  | { t: "ctx"; used: number; size: number; parts?: { input: number; cacheRead: number; cacheWrite: number; output: number } };

const rel = (p: string, root: string) => (p.startsWith(root + "/") ? p.slice(root.length + 1) : p);
const firstLine = (s: string, n = 90) => (s.split("\n")[0] ?? "").slice(0, n);
export const isAgentTool = (n: string) => n === "Task" || n === "Agent";

export function summarize(name: string, input: Record<string, unknown>, root: string): { summary: string; diff?: { del: string; add: string }; file?: string } {
  const fp = typeof input.file_path === "string" ? input.file_path : typeof input.notebook_path === "string" ? input.notebook_path : undefined;
  switch (name) {
    case "Read": return { summary: rel(fp ?? "", root) };
    case "Write": return { summary: rel(fp ?? "", root), file: fp };
    case "Edit": case "MultiEdit": case "NotebookEdit":
      return { summary: rel(fp ?? "", root), file: fp, diff: typeof input.old_string === "string" ? { del: String(input.old_string), add: String(input.new_string ?? "") } : undefined };
    case "Bash": return { summary: firstLine(String(input.description ?? input.command ?? ""), 120) };
    case "Grep": case "Glob": return { summary: String(input.pattern ?? "") };
    case "WebFetch": return { summary: String(input.url ?? "") };
    case "WebSearch": return { summary: String(input.query ?? "") };
    case "Task": case "Agent": return { summary: String(input.description ?? "") };
    case "TodoWrite": return { summary: `${Array.isArray(input.todos) ? input.todos.length : 0} items` };
    case "Skill": return { summary: String(input.skill ?? input.name ?? "") };
    default: {
      if (name.startsWith("mcp__")) { const [, srv, ...t] = name.split("__"); return { summary: `${srv} · ${t.join("__")}` }; }
      return { summary: firstLine(JSON.stringify(input), 100) };
    }
  }
}

const usageOf = (u: any): Usage => ({
  input: Number(u?.input_tokens) || 0, output: Number(u?.output_tokens) || 0,
  cacheRead: Number(u?.cache_read_input_tokens) || 0, cacheWrite: Number(u?.cache_creation_input_tokens) || 0,
  thinking: Number(u?.output_tokens_details?.thinking_tokens) || 0,
});

const resultText = (c: unknown): string => {
  if (typeof c === "string") return c;
  if (Array.isArray(c)) return c.map((b: any) => (b?.type === "text" ? b.text : b?.type === "image" ? "[image]" : "")).filter(Boolean).join("\n");
  return c == null ? "" : JSON.stringify(c);
};

export function parse(line: string, root: string): Ev[] {
  let j: any;
  try { j = JSON.parse(line); } catch { return []; }
  const parent: string | undefined = j.parent_tool_use_id || undefined;
  switch (j.type) {
    case "system": return parseSystem(j);
    case "stream_event": {
      if (parent) return []; // a sub-agent's own text arrives as complete messages
      const e = j.event ?? {};
      if (e.type === "content_block_start") {
        const b = e.content_block ?? {};
        if (b.type === "text") return [{ t: "start", block: "text" }];
        if (b.type === "thinking") return [{ t: "start", block: "thinking" }];
        if (b.type === "tool_use") return [{ t: "start", block: "tool", id: b.id, name: b.name }];
      } else if (e.type === "content_block_delta") {
        if (e.delta?.type === "input_json_delta" && typeof e.delta.partial_json === "string") return [{ t: "toolInput", partial: e.delta.partial_json }];
        if (e.delta?.type === "text_delta" && e.delta.text) return [{ t: "delta", block: "text", text: String(e.delta.text) }];
        if (e.delta?.type === "thinking_delta" && e.delta.thinking) return [{ t: "delta", block: "thinking", text: String(e.delta.thinking) }];
      } else if (e.type === "content_block_stop") return [{ t: "stop" }];
      return [];
    }
    case "assistant": {
      const blocks: Msg[] = []; const touched: string[] = [];
      for (const b of j.message?.content ?? []) {
        if (b.type === "text" && b.text?.trim()) blocks.push({ kind: "text", text: b.text });
        else if (b.type === "thinking") blocks.push({ kind: "thinking", text: String(b.thinking ?? "") });
        else if (b.type === "tool_use") {
          const s = summarize(b.name, b.input ?? {}, root);
          if (s.file) touched.push(s.file);
          blocks.push({ kind: "tool", id: b.id, name: b.name, summary: s.summary, input: b.input ?? {}, diff: s.diff, state: "run", t0: Date.now(), agent: isAgentTool(b.name) ? { description: String(b.input?.description ?? ""), type: String(b.input?.subagent_type ?? "agent"), status: "running", tokens: 0, tools: 0, ms: 0 } : undefined });
        }
      }
      const u = j.message?.usage; const ctx = u && !parent ? (Number(u.input_tokens) || 0) + (Number(u.cache_read_input_tokens) || 0) + (Number(u.cache_creation_input_tokens) || 0) : undefined;
      return blocks.length || ctx ? [{ t: "blocks", blocks, parent, ctx, touched, streamed: j.tern_streamed === true }] : [];
    }
    case "user": {
      const c = j.message?.content; if (!Array.isArray(c)) return [];
      const items = c.filter((b: any) => b.type === "tool_result").map((b: any) => ({ id: String(b.tool_use_id), text: resultText(b.content), err: !!b.is_error }));
      return items.length ? [{ t: "results", items, parent }] : [];
    }
    case "result": {
      const windows: Record<string, number> = {};
      for (const [m, v] of Object.entries<any>(j.modelUsage ?? {})) if (v?.contextWindow) windows[m] = Number(v.contextWindow);
      const model = Object.keys(j.modelUsage ?? {}).pop();
      return [{ t: "result", error: !!j.is_error && j.terminal_reason !== "aborted_streaming", interrupted: j.terminal_reason === "aborted_streaming", text: typeof j.result === "string" ? j.result : "", cost: Number(j.total_cost_usd) || 0, ms: Number(j.duration_ms) || 0, turns: Number(j.num_turns) || 0, usage: usageOf(j.usage), windows, model,
        denials: (j.permission_denials ?? []).map((d: any) => ({ tool: String(d.tool_name), input: d.tool_input ?? {} })) }];
    }
    case "rate_limit_event": {
      const w = j.rate_limit_info?.unifiedWindows ?? {};
      return [{ t: "rate", five: w.five_hour ? { used: Number(w.five_hour.utilization) || 0, resets: Number(w.five_hour.resetsAt) || 0 } : undefined, week: w.seven_day ? { used: Number(w.seven_day.utilization) || 0, resets: Number(w.seven_day.resetsAt) || 0 } : undefined }];
    }
    case "control_request": {
      const r = j.request ?? {};
      if (r.subtype !== "can_use_tool") return [];
      return [{ t: "perm", requestId: String(j.request_id), tool: String(r.tool_name), input: r.input ?? {}, toolUseId: r.tool_use_id, suggestions: r.permission_suggestions }];
    }
    case "prompt_suggestion": return j.suggestion ? [{ t: "suggest", text: String(j.suggestion) }] : [];
    case "tern": if (j.what === "notice" && j.text) return [{ t: "notice", text: String(j.text) }]; // a /command's result, from the CLI
      if (j.what === "context") return [{ t: "ctx", used: Number(j.used) || 0, size: Number(j.size) || 0, parts: j.parts }];
      return ["busy", "prompt", "mode", "terminal", "terminal_done", "slash", "drop_open", "cli_waiting"].includes(j.what) ? [{ t: "tern", what: j.what, text: j.text ?? j.why ?? undefined, mode: j.mode ?? undefined }] : [];
    default: return [];
  }
}

function parseSystem(j: any): Ev[] {
  switch (j.subtype) {
    case "background_tasks_changed": return [{ t: "tasks", tasks: (j.tasks ?? []).map((t: any) => ({ id: String(t.task_id), description: String(t.description ?? ""), kind: String(t.task_type ?? "task") })) }];
    case "init": return [{ t: "init", sessionId: String(j.session_id ?? ""), model: j.model, info: {
      version: j.claude_code_version, model: j.model, permissionMode: j.permissionMode, tools: Array.isArray(j.tools) ? j.tools.length : 0,
      mcp: (j.mcp_servers ?? []).map((m: any) => ({ name: String(m.name), status: String(m.status) })),
      agents: (j.agents ?? []).map(String), skills: (j.skills ?? []).map(String), plugins: (j.plugins ?? []).map((p: any) => String(p?.name ?? p)),
      slash: (j.slash_commands ?? []).map(String), outputStyle: j.output_style } }];
    case "status": return [{ t: "status", status: j.status ?? null }];
    case "thinking_tokens": return [{ t: "thinkingTokens", n: Number(j.estimated_tokens) || 0 }];
    case "task_started": return [{ t: "agent", toolUseId: String(j.tool_use_id), patch: { taskId: j.task_id ? String(j.task_id) : undefined, description: String(j.description ?? ""), type: String(j.subagent_type ?? "agent"), background: !!j.is_backgrounded, status: "running" } }];
    case "task_progress": return [{ t: "agent", toolUseId: String(j.tool_use_id), patch: { tokens: Number(j.usage?.total_tokens) || 0, tools: Number(j.usage?.tool_uses) || 0, ms: Number(j.usage?.duration_ms) || 0, last: j.last_tool_name ? String(j.last_tool_name) : undefined } }];
    case "task_notification": return [{ t: "agent", toolUseId: String(j.tool_use_id), patch: { status: j.status === "completed" ? "done" : j.status === "stopped" ? "stopped" : "failed" } }];
    case "compact_boundary": return [{ t: "compact", before: Number(j.compact_metadata?.pre_tokens) || undefined }];
    case "permission_denied": return [{ t: "notice", text: `Denied: ${j.tool_name ?? "a tool"}` }];
    case "commands_changed": return [{ t: "commands", names: (j.commands ?? []).map((c: any) => String(c.name)) }];
    default: return [];
  }
}

/** Rebuild chat messages from a Claude Code transcript (~/.claude/projects/.../<id>.jsonl) so /resume shows history. */
export function msgsFromTranscript(lines: string[], root: string): Msg[] {
  const msgs: Msg[] = [];
  const results = new Map<string, { text: string; err: boolean }>();
  for (const line of lines) {
    let j: any; try { j = JSON.parse(line); } catch { continue; }
    if (j.isSidechain) continue;
    if (j.type === "user" && Array.isArray(j.message?.content)) for (const b of j.message.content) if (b.type === "tool_result") results.set(String(b.tool_use_id), { text: resultText(b.content), err: !!b.is_error });
  }
  for (const line of lines) {
    let j: any; try { j = JSON.parse(line); } catch { continue; }
    if (j.isSidechain) continue;
    if (j.type === "user") {
      if (j.isMeta) continue;
      const c = j.message?.content;
      const text = typeof c === "string" ? c : Array.isArray(c) ? c.filter((b: any) => b.type === "text").map((b: any) => b.text).join("\n") : "";
      if (text.trim() && !text.trimStart().startsWith("<")) msgs.push({ kind: "user", text: text.trim() });
    } else if (j.type === "assistant") {
      for (const e of parse(line, root)) if (e.t === "blocks") for (const b of e.blocks) {
        if (b.kind === "tool") { const r = results.get(b.id); msgs.push({ ...b, state: r?.err ? "err" : "done", result: r?.text.slice(0, 4000), t0: undefined, agent: b.agent && { ...b.agent, status: "done" } }); }
        else if (b.kind === "thinking") { if (b.text.trim()) msgs.push(b); }
        else msgs.push(b);
      }
    }
  }
  return msgs;
}
