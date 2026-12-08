import { describe, it, expect } from "vitest";
import { readLog } from "./clilog";

const L = (o: object) => JSON.stringify(o);
const usage = (i: number, o: number, cr = 0, cw = 0) => ({ input_tokens: i, output_tokens: o, cache_read_input_tokens: cr, cache_creation_input_tokens: cw });
const lines = [
  L({ type: "user", isMeta: true, message: { content: "<command-name>/clear</command-name>" } }),
  L({ type: "user", message: { content: "fix the test" } }),
  // one API message logged as two lines (text, then a tool call), each repeating the same usage
  L({ type: "assistant", message: { id: "m1", model: "claude-opus-5-5", usage: usage(10, 50, 1000, 200), content: [{ type: "text", text: "Looking." }] } }),
  L({ type: "assistant", message: { id: "m1", model: "claude-opus-5-5", usage: usage(10, 50, 1000, 200), content: [{ type: "tool_use", id: "t1", name: "Read", input: { file_path: "/p/a.ts" } }] } }),
  L({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: "t1", content: "export {}" }] } }),
  L({ type: "assistant", message: { id: "m2", model: "claude-opus-5-5", usage: usage(5, 20, 1300, 0), content: [{ type: "text", text: "Fixed." }] } }),
  L({ type: "assistant", isSidechain: true, message: { id: "s1", usage: usage(999, 999), content: [{ type: "text", text: "sub-agent" }] } }),
  L({ type: "user", message: { content: [{ type: "text", text: "thanks" }] } }),
  L({ type: "assistant", message: { id: "m3", model: "claude-opus-5-5", usage: usage(3, 7, 1400, 10), content: [{ type: "text", text: "Welcome." }] } }),
];

describe("CLI session log", () => {
  const log = readLog(lines, "/p");
  it("finds one turn per message of yours (not commands, tool results or sub-agents)", () => expect(log.turns.length).toBe(2));
  it("counts each API message's usage once, even when logged on several lines", () =>
    expect(log.turns[0]).toMatchObject({ input: 15, output: 70, cacheRead: 2300, cacheWrite: 200, model: "claude-opus-5-5" }));
  it("context is the size of the latest request", () => { expect(log.context).toBe(3 + 1400 + 10 + 7); expect(log.window).toBe(200_000); });
  it("keeps the messages for the panel: yours, text and tool cards with results", () => {
    expect(log.msgs.map((m) => m.kind)).toEqual(["user", "text", "tool", "text", "user", "text"]);
    expect(log.msgs[2]).toMatchObject({ name: "Read", result: "export {}" });
  });
  it("a 1M-context model gets the larger window", () => expect(readLog([lines[1], L({ type: "assistant", message: { id: "x", model: "claude-opus-5-5[1m]", usage: usage(1, 1) } })], "/p").window).toBe(1_000_000));
});
