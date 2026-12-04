/** Next-prompt suggestions made by Tern (Claude Code does not send them in the mode Tern runs it in). */

/** When Claude ends with a question that lists options and marks one as recommended, that option's label. No model call. */
export function recommendedOption(text: string): string | null {
  const tail = text.slice(-1500);
  if (!/\?/.test(tail)) return null;
  for (const line of tail.split("\n")) {
    const m = /^\s*(?:[-*•]|\d+[.)]|\(?[a-z]\))\s+\**([^:—–\n*]{1,60}?)\**\s*(?:\((?:recommended|suggested|default)\)|[:—–-]\s*.*\b(?:recommended|suggested)\b)/i.exec(line);
    if (m) return m[1].replace(/\s*\((?:recommended|suggested|default)\)\s*$/i, "").trim();
  }
  return null;
}

/** Does the reply end by asking the user something? Then a suggestion is worth making. */
export const endsWithQuestion = (text: string) => /\?\s*(\*\*)?\s*$/.test(text.trim()) || /\?[^?]{0,400}$/.test(text.trim().slice(-600)) && /\n\s*(?:[-*•]|\d+[.)])\s+/.test(text.slice(-600));

export const SUGGEST_PROMPT = "Predict the user's most likely next message in this conversation, as they would type it. If your last message asked a question with options, answer with the option you would recommend (just its short label, e.g. \"No\" or \"Yes, add it\"). Keep it under 12 words. Reply with only that text, no quotes, no explanation.";
