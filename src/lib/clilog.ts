// Reading a Claude Code session log (~/.claude/projects/.../<id>.jsonl) for the Claude CLI view's rich panel.
import { msgsFromTranscript, Msg } from "./claude";

/** What one turn (a message of yours and everything Claude did for it) used, from the session log. */
export interface TurnStat { input: number; output: number; cacheRead: number; cacheWrite: number; model?: string; context: number }
export interface SessionLog { msgs: Msg[]; turns: TurnStat[]; context: number; window: number; model?: string }

const isUserTurn = (j: any) => { if (j.type !== "user" || j.isMeta || j.isSidechain) return false; const c = j.message?.content;
  const t = typeof c === "string" ? c : Array.isArray(c) ? c.filter((b: any) => b.type === "text").map((b: any) => b.text).join("\n") : ""; return !!t.trim() && !t.trimStart().startsWith("<"); };

/** Messages plus per-turn token use and the current context size. A streamed reply can be logged as several lines of one
 *  API message, each repeating its usage, so usage counts once per message id. */
export function readLog(lines: string[], cwd: string): SessionLog {
  const turns: TurnStat[] = []; const seen = new Set<string>(); let context = 0, model: string | undefined;
  for (const line of lines) {
    let j: any; try { j = JSON.parse(line); } catch { continue; }
    if (isUserTurn(j)) { turns.push({ input: 0, output: 0, cacheRead: 0, cacheWrite: 0, context: 0 }); continue; }
    if (j.type !== "assistant" || j.isSidechain) continue;
    const u = j.message?.usage, id = j.message?.id; if (!u || !turns.length || (id && seen.has(id))) continue; if (id) seen.add(id);
    const t = turns[turns.length - 1];
    t.input += u.input_tokens ?? 0; t.output += u.output_tokens ?? 0; t.cacheRead += u.cache_read_input_tokens ?? 0; t.cacheWrite += u.cache_creation_input_tokens ?? 0;
    context = (u.input_tokens ?? 0) + (u.cache_read_input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0) + (u.output_tokens ?? 0);
    t.context = context; if (j.message?.model) t.model = model = j.message.model;
  }
  return { msgs: msgsFromTranscript(lines, cwd), turns, context, window: /\[1m\]|1m/i.test(model ?? "") ? 1_000_000 : 200_000, model };
}
