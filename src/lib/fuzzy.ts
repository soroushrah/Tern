/** Subsequence fuzzy score; higher is better, null = no match. Prefers filename hits and word starts. */
export function fuzzyScore(query: string, path: string): number | null {
  if (!query) return 0;
  const q = query.toLowerCase();
  const cut = path.lastIndexOf("/") + 1;
  const inBase = scoreIn(q, path.slice(cut));
  if (inBase !== null) return 1000 + inBase;
  return scoreIn(q, path);
}
function scoreIn(q: string, orig: string): number | null {
  const s = orig.toLowerCase();
  let qi = 0, score = 0, prev = -2;
  for (let i = 0; i < s.length && qi < q.length; i++) {
    if (s[i] === q[qi]) {
      score += 10;
      if (i === prev + 1) score += 15;
      const hump = orig[i] !== s[i] && i > 0 && orig[i - 1] === s[i - 1];
      if (i === 0 || "/._-".includes(s[i - 1]) || hump) score += 25;
      prev = i; qi++;
    }
  }
  if (qi < q.length) return null;
  return score - s.length * 0.2;
}
export function fuzzyFilter<T>(items: T[], query: string, get: (t: T) => string, limit = 50): T[] {
  if (!query) return items.slice(0, limit);
  const scored: [number, T][] = [];
  for (const it of items) {
    const s = fuzzyScore(query, get(it));
    if (s !== null) scored.push([s, it]);
  }
  return scored.sort((a, b) => b[0] - a[0]).slice(0, limit).map((x) => x[1]);
}
