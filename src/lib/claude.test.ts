import { describe, it, expect } from "vitest";
import { parseLine, msgsFromTranscript } from "./claude";
const R = "/p";
describe("claude stream parser", () => {
  it("reads session id from init", () => expect(parseLine('{"type":"system","subtype":"init","session_id":"abc"}', R).cliId).toBe("abc"));
  it("turns text and tool_use into messages, tracks touched files", () => {
    const r = parseLine(JSON.stringify({ type: "assistant", message: { content: [
      { type: "text", text: "Hi" },
      { type: "tool_use", id: "t1", name: "Edit", input: { file_path: "/p/a/B.php", old_string: "x", new_string: "y" } }] } }), R);
    expect(r.msgs[0]).toEqual({ kind: "text", text: "Hi" });
    expect(r.msgs[1]).toMatchObject({ kind: "tool", name: "Edit", summary: "a/B.php", diff: { del: "x", add: "y" } });
    expect(r.touched).toEqual(["/p/a/B.php"]);
  });
  it("marks tool results", () => expect(parseLine(JSON.stringify({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1", is_error: true }] } }), R).toolDone).toEqual([{ id: "t1", err: true }]));
  it("reports finish and errors", () => {
    expect(parseLine('{"type":"result","is_error":false}', R).finished).toEqual({ error: false });
    expect(parseLine('{"type":"result","is_error":true,"result":"boom"}', R).msgs[0]).toEqual({ kind: "error", text: "boom" });
  });
  it("ignores garbage", () => expect(parseLine("not json", R).msgs).toEqual([]));
});

import fixture from "./real-claude.fixture.jsonl?raw";
describe("real claude CLI output (fixture captured from `claude -p --output-format stream-json`)", () => {
  it("yields session id, the assistant text and a clean finish", () => {
    const lines = fixture.trim().split("\n");
    const rs = lines.map((l) => parseLine(l, "/p"));
    expect(rs.some((r) => !!r.cliId)).toBe(true);
    expect(rs.flatMap((r) => r.msgs).some((m) => m.kind === "text" && /pong/i.test(m.text))).toBe(true);
    expect(rs[rs.length - 1]?.finished).toEqual({ error: false });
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
  it("keeps real prompts/replies, drops meta + sidechain, resolves tool state", () => {
    const m = msgsFromTranscript(L, R);
    expect(m.map((x) => x.kind)).toEqual(["user", "text", "tool", "text"]);
    expect((m[2] as any).state).toBe("done");
    expect((m[0] as any).text).toBe("fix the cart");
  });
});

describe("usage and cost", () => {
  it("reads cost and duration from the result line", () => {
    expect(parseLine('{"type":"result","is_error":false,"total_cost_usd":0.0421,"duration_ms":5300}', "/p").usage).toEqual({ cost: 0.0421, ms: 5300 });
    expect(parseLine('{"type":"result","is_error":false}', "/p").usage).toBeUndefined();
  });
});

import streamFixture from "./real-claude-stream.fixture.jsonl?raw";
describe("streaming (claude --include-partial-messages)", () => {
  it("reads text deltas from a real capture and still ends with the full assistant message", () => {
    const rs = streamFixture.trim().split("\n").map((l) => parseLine(l, "/p"));
    const deltas = rs.map((r) => r.partial?.text).filter(Boolean) as string[];
    expect(rs.some((r) => r.partial?.start)).toBe(true);
    expect(deltas.length).toBeGreaterThan(1);
    const final = rs.flatMap((r) => r.msgs).find((m) => m.kind === "text");
    expect(final && "text" in final && final.text).toBe(deltas.join(""));   // the streamed pieces add up to the final text
  });
  it("partial events carry no message of their own", () => {
    const r = parseLine('{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}}', "/p");
    expect(r.partial).toEqual({ text: "hi" }); expect(r.msgs).toEqual([]);
  });
});
