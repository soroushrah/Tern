import { BgTask, Msg, Ev, Usage, ZERO_USAGE, SessionInfo, Todo, AgentInfo, isAgentTool } from "./claude";

export type Status = "idle" | "working" | "waiting" | "done" | "error";
/** The part of a session that Claude's event stream drives. */
export interface ConvoFields {
  msgs: Msg[]; status: Status; cliId?: string; model?: string; info?: SessionInfo;
  ctx?: number; window?: number; usage: Usage; cost: number; lastTotal?: number;
  todos?: Todo[]; tasks?: BgTask[]; suggestion?: string; thinkingTokens?: number; compacting?: boolean; turns: number;
  /** CLI engine: what fills the context, from the CLI's status line */ ctxParts?: { input: number; cacheRead: number; cacheWrite: number; output: number };
}
export const blankConvo = (): ConvoFields => ({ msgs: [], status: "idle", usage: { ...ZERO_USAGE }, cost: 0, turns: 0 });

const RESULT_MAX = 20000;
type Tool = Extract<Msg, { kind: "tool" }>;

function mapTool(list: Msg[], id: string, f: (t: Tool) => Tool): Msg[] | null {
  let hit = false;
  const out = list.map((m) => {
    if (m.kind !== "tool") return m;
    if (m.id === id) { hit = true; return f(m); }
    if (m.kids) { const k = mapTool(m.kids, id, f); if (k) { hit = true; return { ...m, kids: k }; } }
    return m;
  });
  return hit ? out : null;
}
const lastIdx = (list: Msg[], pred: (m: Msg) => boolean) => { for (let i = list.length - 1; i >= 0; i--) if (pred(list[i])) return i; return -1; };
const clean = <T extends object>(o: T): Partial<T> => Object.fromEntries(Object.entries(o).filter(([, v]) => v !== undefined)) as Partial<T>;

/** Fold one complete assistant message (its blocks) into a message list, replacing the streamed versions of the same blocks. */
function applyBlocks(list: Msg[], blocks: Msg[], now: number): Msg[] {
  const out = [...list];
  for (const b of blocks) {
    if (b.kind === "text") {
      const i = out.findIndex((x) => x.kind === "text" && x.open);
      if (i >= 0) out[i] = { kind: "text", text: b.text }; else out.push({ kind: "text", text: b.text });
    } else if (b.kind === "thinking") {
      const i = out.findIndex((x) => x.kind === "thinking" && x.open);
      if (i >= 0) { const o = out[i] as Extract<Msg, { kind: "thinking" }>; out[i] = { kind: "thinking", text: b.text || o.text, ms: o.t0 ? now - o.t0 : o.ms }; }
      else if (b.text.trim()) out.push({ kind: "thinking", text: b.text });
    } else if (b.kind === "tool") {
      const i = out.findIndex((x) => x.kind === "tool" && x.id === b.id);
      if (i >= 0) { const o = out[i] as Tool; out[i] = { ...o, input: b.input, summary: b.summary, diff: b.diff, open: false, t0: o.t0 ?? b.t0, agent: b.agent ? { ...b.agent, ...clean(o.agent ?? {}) } as AgentInfo : o.agent }; }
      else out.push(b);
    } else out.push(b);
  }
  return out;
}

/** Apply one Claude event to a session; returns the fields that changed. `now` is injected so tests are deterministic. */
export function reduce(s: ConvoFields, ev: Ev, now = Date.now()): Partial<ConvoFields> {
  switch (ev.t) {
    case "init": return { cliId: ev.sessionId || s.cliId, model: ev.model ?? s.model, info: ev.info.tools || !s.info ? ev.info : { ...s.info, model: ev.info.model ?? s.info.model } };
    case "ctx": return ev.used && ev.size ? { ctx: ev.used, window: ev.size, ctxParts: ev.parts } : {};
    case "tern": // CLI engine
      if (ev.what === "busy") return s.status === "working" || s.status === "waiting" ? {} : { status: "working" };
      if (ev.what === "prompt" && ev.text) { // typed in the CLI itself; one you sent from the chat is already here
        const recent = s.msgs.slice(-12).filter((m) => m.kind === "user").map((m) => (m as { text: string }).text.trim());
        if (recent.includes(ev.text.trim())) return s.status === "working" || s.status === "waiting" ? {} : { status: "working" };
        return { msgs: [...s.msgs, { kind: "user", text: ev.text }], status: "working" };
      }
      if (ev.what === "slash") return s.status === "working" ? { status: "idle" } : {}; // handed to the CLI; a real turn says "busy"
      if (ev.what === "drop_open") return { msgs: s.msgs.filter((m) => !((m.kind === "text" || m.kind === "thinking") && m.open)) }; // a live stream broke off: the CLI retries it
      return {};
    case "start": {
      const m: Msg = ev.block === "text" ? { kind: "text", text: "", streaming: true, open: true }
        : ev.block === "thinking" ? { kind: "thinking", text: "", streaming: true, open: true, t0: now }
        : { kind: "tool", id: ev.id ?? "", name: ev.name ?? "", summary: "", state: "run", t0: now, open: true, agent: isAgentTool(ev.name ?? "") ? { description: "", type: "agent", status: "running", tokens: 0, tools: 0, ms: 0 } : undefined };
      return { msgs: [...s.msgs, m], status: s.status === "waiting" ? s.status : "working" };
    }
    case "delta": {
      const i = lastIdx(s.msgs, (m) => m.kind === ev.block && !!(m as { streaming?: boolean }).streaming);
      if (i < 0) return { msgs: [...s.msgs, ev.block === "text" ? { kind: "text", text: ev.text, streaming: true, open: true } : { kind: "thinking", text: ev.text, streaming: true, open: true, t0: now }] };
      const msgs = [...s.msgs]; const m = msgs[i] as Extract<Msg, { kind: "text" | "thinking" }>;
      msgs[i] = { ...m, text: m.text + ev.text }; return { msgs };
    }
    case "stop": {
      const i = lastIdx(s.msgs, (m) => (m.kind === "text" || m.kind === "thinking") && !!m.streaming);
      if (i < 0) return {};
      const msgs = [...s.msgs]; const m = msgs[i] as Extract<Msg, { kind: "text" | "thinking" }>;
      msgs[i] = m.kind === "thinking" ? { ...m, streaming: false, ms: m.t0 ? now - m.t0 : m.ms } : { ...m, streaming: false }; return { msgs };
    }
    case "blocks": {
      const p: Partial<ConvoFields> = {};
      if (ev.ctx) p.ctx = ev.ctx;
      if (ev.parent) {
        const m = mapTool(s.msgs, ev.parent, (t) => ({ ...t, kids: applyBlocks(t.kids ?? [], ev.blocks, now) }));
        if (m) p.msgs = m;
      } else {
        p.msgs = applyBlocks(s.msgs, ev.blocks, now);
        const td = [...ev.blocks].reverse().find((b) => b.kind === "tool" && b.name === "TodoWrite") as Tool | undefined;
        if (td && Array.isArray(td.input?.todos)) p.todos = td.input.todos as Todo[];
      }
      return p;
    }
    case "results": {
      let msgs = s.msgs;
      for (const r of ev.items) {
        // a background agent's tool result only says it was launched: it keeps running until its own end is reported
        const launched = /^Async agent launched/i.test(r.text.trim());
        const m = mapTool(msgs, r.id, (t) => ({ ...t, state: r.err ? "err" : "done", result: r.text.slice(0, RESULT_MAX), ms: t.t0 ? now - t.t0 : t.ms, agent: t.agent && launched && !r.err ? { ...t.agent, background: true } : t.agent && (t.agent.status === "running" ? { ...t.agent, status: r.err ? "failed" : "done" } : t.agent) }));
        if (m) msgs = m;
      }
      return { msgs };
    }
    case "agent": {
      const m = mapTool(s.msgs, ev.toolUseId, (t) => ({ ...t, agent: { description: "", type: "agent", status: "running", tokens: 0, tools: 0, ms: 0, ...(t.agent ?? {}), ...clean(ev.patch) } as AgentInfo }));
      return m ? { msgs: m } : {};
    }
    case "tasks": return { tasks: ev.tasks };
    case "toolInput": {
      const i = lastIdx(s.msgs, (m) => m.kind === "tool" && m.state === "run" && !!m.open);
      if (i < 0) return {};
      const msgs = [...s.msgs]; const t = msgs[i] as Tool; const raw = (t.raw ?? "") + ev.partial;
      const grab = (k: string) => { const m = new RegExp(`"${k}"\\s*:\\s*"((?:[^"\\\\]|\\\\.)*)`).exec(raw); if (!m) return undefined; try { return JSON.parse(`"${m[1]}"`) as string; } catch { return m[1].replace(/\\n/g, "\n").replace(/\\"/g, '"'); } };
      const input: Record<string, unknown> = { ...(t.input ?? {}) };
      for (const k of ["command", "file_path", "path", "pattern", "url", "description", "prompt", "content", "old_string", "new_string"]) { const v = grab(k); if (v !== undefined) input[k] = v; }
      const summary = t.name === "Bash" ? String(input.description ?? input.command ?? t.summary) : String(input.file_path ?? input.path ?? input.pattern ?? input.url ?? input.description ?? t.summary);
      msgs[i] = { ...t, raw, input, summary: summary.split("\n")[0].slice(0, 120) }; return { msgs };
    }
    case "thinkingTokens": return { thinkingTokens: ev.n };
    case "status": return { compacting: ev.status === "compacting" };
    case "compact": return { msgs: [...s.msgs, { kind: "notice", text: ev.before ? `Conversation compacted (was ${Math.round(ev.before / 1000)}k tokens)` : "Conversation compacted" }], ctx: undefined };
    case "result": {
      const delta = Math.max(0, ev.cost - (s.lastTotal ?? 0));
      const win = ev.model ? ev.windows[ev.model] : Object.values(ev.windows)[0];
      const settle = (list: Msg[]): Msg[] => list.filter((m) => !(m.kind === "text" && m.open && !m.text)).map((m) => {
        if (m.kind === "text") return m.streaming || m.open ? { kind: "text", text: m.text } : m;
        if (m.kind === "thinking") return m.streaming || m.open ? { kind: "thinking", text: m.text, ms: m.ms } : m;
        if (m.kind === "tool") return { ...m, open: false, state: m.state === "run" ? "stopped" : m.state, kids: m.kids && settle(m.kids), agent: m.agent && m.agent.status === "running" && !m.agent.background ? { ...m.agent, status: "stopped" } : m.agent }; // background agents go on after the turn
        if (m.kind === "perm" && m.state === "pending") return { ...m, state: "denied", note: "expired" };
        if (m.kind === "ask" && m.state === "pending") return { ...m, state: "answered" };
        if (m.kind === "plan" && m.state === "pending") return { ...m, state: "rejected" };
        return m;
      });
      let msgs = settle(s.msgs);
      if (ev.interrupted) msgs = [...msgs, { kind: "notice", text: "Interrupted" }];
      else if (ev.error) msgs = [...msgs, { kind: "error", text: ev.text || "Claude stopped with an error" }];
      msgs = [...msgs, { kind: "turn", ms: ev.ms, cost: delta, usage: ev.usage, turns: ev.turns, model: ev.model }];
      const u = ev.usage;
      return {
        msgs, status: ev.error ? "error" : ev.interrupted ? "idle" : "done", lastTotal: ev.cost, cost: s.cost + delta, turns: s.turns + 1,
        usage: { input: s.usage.input + u.input, output: s.usage.output + u.output, cacheRead: s.usage.cacheRead + u.cacheRead, cacheWrite: s.usage.cacheWrite + u.cacheWrite, thinking: s.usage.thinking + u.thinking },
        window: win ?? s.window, model: ev.model ?? s.model, thinkingTokens: undefined, compacting: false,
      };
    }
    case "perm": {
      const base = { id: ev.requestId };
      const m: Msg = ev.tool === "AskUserQuestion" ? { kind: "ask", ...base, toolUseId: ev.toolUseId, input: ev.input, questions: ((ev.input.questions as any[]) ?? []).map((q) => ({ question: String(q.question), header: String(q.header ?? ""), options: (q.options ?? []).map((o: any) => ({ label: String(o.label), description: o.description })), multiSelect: !!q.multiSelect })), state: "pending" }
        : ev.tool === "ExitPlanMode" ? { kind: "plan", ...base, toolUseId: ev.toolUseId, plan: String(ev.input.plan ?? ""), state: "pending" }
        : { kind: "perm", ...base, tool: ev.tool, input: ev.input, suggestions: ev.suggestions, state: "pending" };
      return { msgs: [...s.msgs, m], status: "waiting" };
    }
    case "notice": return { msgs: [...s.msgs, { kind: "notice", text: ev.text }] };
    case "suggest": return { suggestion: ev.text };
    case "commands": return s.info ? { info: { ...s.info, slash: ev.names } } : {};
    case "rate": return {};
  }
}

/** Mark a pending permission/question/plan card as answered (the answer itself is sent to Claude by the caller). */
export function resolveCard(msgs: Msg[], requestId: string, f: (m: Msg) => Msg): Msg[] {
  return msgs.map((m) => ((m.kind === "perm" || m.kind === "ask" || m.kind === "plan") && m.id === requestId ? f(m) : m));
}
