import { describe, it, expect } from "vitest";
import { readFileSync } from "node:fs";
const css = readFileSync(new URL("../styles.css", import.meta.url), "utf8");

const block = (sel: string) => { const i = css.indexOf(sel + "{"); return css.slice(i, css.indexOf("}", i)); };
const defs = (b: string) => Object.fromEntries([...b.matchAll(/(--[\w-]+):([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
const dark = defs(block(":root")), light = defs(block(':root[data-theme="light"]'));

describe("theme variables", () => {
  it("never reference themselves", () => {
    for (const [k, v] of [...Object.entries(dark), ...Object.entries(light)]) expect(v, k).not.toBe(`var(${k})`);
  });
  it("every variable used in CSS or the editor theme is defined for dark", () => {
    const src = css + readFileSync(new URL("./editor.ts", import.meta.url), "utf8");
    const used = new Set([...src.matchAll(/var\((--[\w-]+)/g)].map((m) => m[1]));
    const missing = [...used].filter((u) => !(u in dark) && !["--chat-font", "--chat-size", "--code-size"].includes(u));
    expect(missing).toEqual([]);
  });
  it("light theme overrides every color token dark defines", () => {
    const skip = new Set(["--sans", "--mono", "--code-size"]);
    const lacking = Object.keys(dark).filter((k) => !skip.has(k) && !(k in light));
    expect(lacking).toEqual([]);
  });
});
