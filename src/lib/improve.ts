// ✨ Improve for CLI-engine sessions (they have no -p control channel): a one-shot rewrite, using a throwaway
// copy of the session (--fork-session, not saved) for context when it has a conversation.
import { api } from "./api";

const q = (s: string) => `'${s.replace(/'/g, "'\\''")}'`;
export async function improveDraft(cwd: string, sid: string, prompt: string) {
  const has = sid ? (await api.claudeTranscript(cwd, sid).catch(() => [])).length > 0 : false;
  const ctx = has ? `--resume ${q(sid)} --fork-session ` : "";
  const out = await api.shellExec(cwd, `claude -p ${ctx}--no-session-persistence ${q(prompt)} </dev/null 2>/dev/null`);
  return out.trim().replace(/^```\w*\n?|\n?```$/g, "").trim();
}
