import { describe, it, expect } from "vitest";
import { parse, msgsFromTranscript, summarize, Ev } from "./claude";
import { reduce, blankConvo, ConvoFields } from "./session";
import live from "./real-claude-live.fixture.jsonl?raw";
import stream from "./real-claude-stream.fixture.jsonl?raw";
import pong from "./real-claude.fixture.jsonl?raw";

const R = "/p";
const run = (raw: string, root = R) => { let s: ConvoFields = blankConvo(); let t = 1000; const evs: Ev[] = []; for (const l of raw.trim().split("\n")) for (const e of parse(l, root)) { evs.push(e); s = { ...s, ...reduce(s, e, (t += 10)) }; } return { s, evs }; };

describe("parser", () => {
  it("reads init", () => { const e = parse('{"type":"system","subtype":"init","session_id":"abc","model":"m","tools":["a","b"],"mcp_servers":[{"name":"x","status":"failed"}]}', R)[0] as any; expect(e.sessionId).toBe("abc"); expect(e.info.tools).toBe(2); expect(e.info.mcp).toEqual([{ name: "x", status: "failed" }]); });
  it("turns tool_use into a tool message with input and a touched file", () => {
    const e = parse(JSON.stringify({ type: "assistant", message: { content: [{ type: "text", text: "Hi" }, { type: "tool_use", id: "t1", name: "Edit", input: { file_path: "/p/a/B.php", old_string: "x", new_string: "y" } }] } }), R)[0] as any;
    expect(e.blocks[0]).toMatchObject({ kind: "text", text: "Hi" });
    expect(e.blocks[1]).toMatchObject({ kind: "tool", name: "Edit", summary: "a/B.php", diff: { del: "x", add: "y" } });
    expect(e.touched).toEqual(["/p/a/B.php"]);
  });
  it("reads tool results with text and error flag, and keeps the parent for sub-agent messages", () => {
    const e = parse(JSON.stringify({ type: "user", parent_tool_use_id: "P", message: { content: [{ type: "tool_result", tool_use_id: "t1", is_error: true, content: [{ type: "text", text: "boom" }] }] } }), R)[0] as any;
    expect(e).toEqual({ t: "results", items: [{ id: "t1", text: "boom", err: true }], parent: "P" });
  });
  it("garbage and unknown events are ignored", () => { expect(parse("not json", R)).toEqual([]); expect(parse('{"type":"whatever"}', R)).toEqual([]); });
  it("summaries per tool", () => {
    expect(summarize("Bash", { command: "ls -la", description: "List files" }, R).summary).toBe("List files");
    expect(summarize("mcp__drawio__open_drawio_xml", {}, R).summary).toBe("drawio · open_drawio_xml");
    expect(summarize("WebSearch", { query: "tauri" }, R).summary).toBe("tauri");
  });
  it("permission requests, plan and questions become cards", () => {
    const perm = parse('{"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"/p/x"},"permission_suggestions":[{"type":"setMode","mode":"acceptEdits"}]}}', R)[0];
    let s = blankConvo(); s = { ...s, ...reduce(s, perm) };
    expect(s.status).toBe("waiting"); expect(s.msgs[0]).toMatchObject({ kind: "perm", tool: "Write", state: "pending" });
    const ask = parse('{"type":"control_request","request_id":"r2","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[{"question":"Tabs?","header":"Indent","options":[{"label":"Tabs"},{"label":"Spaces"}],"multiSelect":false}]}}}', R)[0];
    s = { ...s, ...reduce(s, ask) }; expect(s.msgs[1]).toMatchObject({ kind: "ask", questions: [{ question: "Tabs?", options: [{ label: "Tabs" }, { label: "Spaces" }] }] });
    const plan = parse('{"type":"control_request","request_id":"r3","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"# Plan"}}}', R)[0];
    s = { ...s, ...reduce(s, plan) }; expect(s.msgs[2]).toMatchObject({ kind: "plan", plan: "# Plan" });
  });
});

describe("real capture: persistent session with a sub-agent, a permission and two turns", () => {
  const { s, evs } = run(live);
  it("nests the sub-agent's own tool calls inside its card instead of the main chat", () => {
    const agent = s.msgs.find((m) => m.kind === "tool" && m.name === "Agent") as any;
    expect(agent).toBeTruthy();
    expect(agent.kids.some((k: any) => k.kind === "tool" && k.name === "Bash")).toBe(true);
    expect(s.msgs.some((m) => m.kind === "tool" && m.name === "Bash")).toBe(false);
  });
  it("tracks the sub-agent's status, tokens and tool count, and keeps its result", () => {
    const agent = s.msgs.find((m) => m.kind === "tool" && m.name === "Agent") as any;
    expect(agent.agent.status).toBe("done"); expect(agent.agent.tokens).toBeGreaterThan(1000); expect(agent.agent.tools).toBeGreaterThanOrEqual(1);
    expect(agent.state).toBe("done"); expect(String(agent.result).length).toBeGreaterThan(0);
  });
  it("shows the Write tool call and the permission request for it", () => {
    expect(s.msgs.some((m) => m.kind === "tool" && m.name === "Write" && m.state === "done")).toBe(true);
    expect(evs.some((e) => e.t === "perm" && e.tool === "Write")).toBe(true);
  });
  it("streamed text becomes exactly one bubble per answer, with no stray open/streaming blocks", () => {
    const texts = s.msgs.filter((m) => m.kind === "text") as any[];
    expect(texts.length).toBeGreaterThanOrEqual(2);
    expect(texts.every((t) => !t.streaming && !t.open && t.text.length > 0)).toBe(true);
  });
  it("two turns: a turn footer each, cost is the per-turn delta of a cumulative total, tokens accumulate", () => {
    const turns = s.msgs.filter((m) => m.kind === "turn") as any[];
    expect(turns.length).toBe(2);
    expect(turns[0].cost).toBeGreaterThan(0.05); expect(turns[1].cost).toBeLessThan(0.02);
    expect(s.cost).toBeCloseTo(turns[0].cost + turns[1].cost, 5); expect(s.cost).toBeLessThan(0.3);
    expect(s.usage.output).toBeGreaterThan(100); expect(s.window).toBeGreaterThan(100000); expect(s.status).toBe("done");
  });
  it("context size comes from the last main-agent message", () => { expect(s.ctx).toBeGreaterThan(10000); });
});

describe("real capture: streamed text only", () => {
  it("one finished bubble, streamed pieces add up", () => {
    const { s, evs } = run(stream);
    const deltas = evs.filter((e) => e.t === "delta").map((e: any) => e.text).join("");
    const texts = s.msgs.filter((m) => m.kind === "text") as any[];
    expect(texts.length).toBe(1); expect(texts[0].text).toBe(deltas); expect(texts[0].streaming).toBeFalsy();
  });
});
describe("real capture: one-shot output", () => {
  it("has a session id, the reply and a clean finish", () => {
    const { s } = run(pong);
    expect(s.cliId).toBeTruthy(); expect(s.msgs.some((m) => m.kind === "text" && /pong/i.test(m.text))).toBe(true); expect(s.status).toBe("done");
  });
});

describe("thinking, interrupt and errors", () => {
  const ev = (o: object) => parse(JSON.stringify(o), R);
  it("thinking streams into one block, keeps its text when the final block is empty, and records how long it took", () => {
    let s = blankConvo(); let t = 0;
    const apply = (o: object) => { for (const e of ev(o)) s = { ...s, ...reduce(s, e, (t += 100)) }; };
    apply({ type: "stream_event", event: { type: "content_block_start", content_block: { type: "thinking" } } });
    apply({ type: "stream_event", event: { type: "content_block_delta", delta: { type: "thinking_delta", thinking: "Let me " } } });
    apply({ type: "stream_event", event: { type: "content_block_delta", delta: { type: "thinking_delta", thinking: "think." } } });
    expect((s.msgs[0] as any).streaming).toBe(true);
    apply({ type: "assistant", message: { content: [{ type: "thinking", thinking: "", signature: "x" }] } });
    apply({ type: "stream_event", event: { type: "content_block_stop" } });
    expect(s.msgs).toHaveLength(1); expect(s.msgs[0]).toMatchObject({ kind: "thinking", text: "Let me think." }); expect((s.msgs[0] as any).ms).toBeGreaterThan(0);
  });
  it("an interrupted turn ends idle with a notice, running tools are marked stopped", () => {
    let s = blankConvo();
    for (const o of [{ type: "assistant", message: { content: [{ type: "tool_use", id: "t", name: "Bash", input: { command: "sleep 9" } }] } }, { type: "result", is_error: true, terminal_reason: "aborted_streaming", total_cost_usd: 0.01, duration_ms: 50, num_turns: 1, usage: {} }])
      for (const e of ev(o)) s = { ...s, ...reduce(s, e) };
    expect(s.status).toBe("idle"); expect(s.msgs.some((m) => m.kind === "notice" && m.text === "Interrupted")).toBe(true);
    expect(s.msgs.find((m) => m.kind === "tool")).toMatchObject({ state: "stopped" });
  });
  it("a real error shows up and sets the error status", () => {
    let s = blankConvo();
    for (const e of ev({ type: "result", is_error: true, result: "boom", total_cost_usd: 0, usage: {} })) s = { ...s, ...reduce(s, e) };
    expect(s.status).toBe("error"); expect(s.msgs.some((m) => m.kind === "error" && m.text === "boom")).toBe(true);
  });
});

describe("transcript loader for /resume", () => {
  const L = [
    JSON.stringify({ type: "user", message: { content: "fix the cart" } }),
    JSON.stringify({ type: "user", isMeta: true, message: { content: "meta noise" } }),
    JSON.stringify({ type: "user", message: { content: "<command-name>/clear</command-name>" } }),
    JSON.stringify({ type: "assistant", message: { content: [{ type: "text", text: "On it" }, { type: "tool_use", id: "t1", name: "Edit", input: { file_path: "/p/a.ts", old_string: "a", new_string: "b" } }] } }),
    JSON.stringify({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1", content: "ok" }] } }),
    JSON.stringify({ type: "assistant", isSidechain: true, message: { content: [{ type: "text", text: "sub-agent" }] } }),
    JSON.stringify({ type: "assistant", message: { content: [{ type: "text", text: "Done" }] } }),
  ];
  it("keeps real prompts/replies, drops meta + sidechain, resolves tool state and result", () => {
    const m = msgsFromTranscript(L, R);
    expect(m.map((x) => x.kind)).toEqual(["user", "text", "tool", "text"]);
    expect((m[2] as any).state).toBe("done"); expect((m[2] as any).result).toBe("ok"); expect((m[0] as any).text).toBe("fix the cart");
  });
});

describe("live tool input and background tasks", () => {
  it("builds the command from streamed input_json_delta pieces, before the tool call is complete", async () => {
    const { reduce, blankConvo } = await import("./session");
    let st: any = blankConvo();
    const apply = (line: object) => { for (const ev of parse(JSON.stringify(line), "/p")) st = { ...st, ...reduce(st, ev, 1000) }; };
    apply({ type: "stream_event", event: { type: "content_block_start", content_block: { type: "tool_use", id: "t1", name: "Bash" } } });
    for (const x of ['{"command":"npm ', 'run build && echo ', 'done","descr']) apply({ type: "stream_event", event: { type: "content_block_delta", delta: { type: "input_json_delta", partial_json: x } } });
    const tool = st.msgs.find((m: any) => m.kind === "tool");
    expect(tool.input.command).toBe("npm run build && echo done");
    expect(tool.state).toBe("run");
  });
  it("tracks background tasks", async () => {
    const evs = parse(JSON.stringify({ type: "system", subtype: "background_tasks_changed", tasks: [{ task_id: "b1", description: "Sleep", task_type: "local_bash" }] }), "/p");
    expect(evs[0]).toEqual({ t: "tasks", tasks: [{ id: "b1", description: "Sleep", kind: "local_bash" }] });
  });
});


import { recommendedOption, endsWithQuestion } from "./suggest";
describe("Tern's own prompt suggestions", () => {
  it("picks the option marked recommended", () => {
    expect(recommendedOption("Which cache?\n- Redis (recommended): fast\n- None: simpler\n")).toBe("Redis");
    expect(recommendedOption("Pick one?\n1. Keep columns — recommended, no change\n2. Per stage")).toBe("Keep columns");
    expect(recommendedOption("Does it need two values?\n- No: keep single columns\n- Yes: store per stage")).toBeNull();
  });
  it("knows when the reply asks the user something", () => {
    expect(endsWithQuestion("Does commission need an applied and an approved value?\n- No: keep\n- Yes: add two columns")).toBe(true);
    expect(endsWithQuestion("Done. All tests pass.")).toBe(false);
  });
});

describe("background agents (CLI engine)", () => {
  it("stay running after 'launched' and after the turn ends, until their own end", () => {
    let s: ConvoFields = blankConvo();
    s = { ...s, ...reduce(s, { t: "blocks", blocks: [{ kind: "tool", id: "A", name: "Agent", summary: "Review", input: {}, state: "run", agent: { description: "Review", type: "general-purpose", status: "running", tokens: 0, tools: 0, ms: 0 } }], touched: [] }) };
    s = { ...s, ...reduce(s, { t: "results", items: [{ id: "A", text: "Async agent launched successfully. agentId: a1", err: false }] }) };
    const ag = () => (s.msgs[0] as any).agent;
    expect(ag().status).toBe("running"); expect(ag().background).toBe(true);
    s = { ...s, ...reduce(s, { t: "result", error: false, interrupted: false, text: "", cost: 0, ms: 1, turns: 1, usage: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, thinking: 0 }, windows: {}, denials: [] }) };
    expect(ag().status).toBe("running");
    s = { ...s, ...reduce(s, { t: "agent", toolUseId: "A", patch: { status: "done" } }) };
    expect(ag().status).toBe("done");
  });
});

