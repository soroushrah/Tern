import { describe, it, expect } from "vitest";
import { DEFAULT_ACTIONS, canon, resolveChain, buildKeymap, lookup } from "./keymap";
import fixture from "./real-keymap.fixture.json";

// DOMParser is not in node; use a tiny shim via happy-dom-free regex parse for the test environment.
import { JSDOM } from "jsdom";
(globalThis as any).DOMParser = new JSDOM().window.DOMParser;

const eff = resolveChain((fixture as any).chain.map((c: [string, string]) => c[1]));
describe("real PhpStorm keymap (chain: $default → Mac OS X → user copy)", () => {
  it("has the user's overrides", () => {
    expect(eff.SelectNextOccurrence.map(canon).sort()).toEqual(["ctrl+g", "meta+j"]);
    expect(eff.InsertLiveTemplate).toEqual([]);
  });
  it("reports real shortcuts for registered actions", () => {
    const rows = DEFAULT_ACTIONS.filter((a) => !a.id.startsWith("Tern.")).map((a) => `${a.id.padEnd(28)} mine=${a.keys.join(",").padEnd(22)} real=${(eff[a.id] ?? ["(none)"]).map(canon).join(",")}`);
    console.log("\n" + rows.join("\n"));
    expect(rows.length).toBeGreaterThan(20);
  });
  it("real keymap drives lookups (⌘N class, ⌘⇧N file, ⌃⇧F find in files, as in PhpStorm on this Mac)", () => {
    const km = buildKeymap(eff);
    expect(lookup(km, "meta+n")?.id).toBe("GotoClass");
    expect(lookup(km, "meta+shift+n")?.id).toBe("GotoFile");
    expect(lookup(km, "ctrl+shift+f")?.id).toBe("FindInPath"); // ⌃⇧F, as in the keymap file
    expect(lookup(km, "meta+shift+f")).toBeUndefined();         // ⌘⇧F is not Find in Files
    expect(lookup(km, "meta+j")?.id).toBe("SelectNextOccurrence"); // user override
    expect(lookup(km, "ctrl+g")?.id).toBe("SelectNextOccurrence"); // user override + Mac OS X, literal Control
    expect(lookup(km, "meta+d")?.id).toBe("EditorDuplicate");
    expect(lookup(km, "meta+b")?.id).toBe("GotoDeclaration");
    expect(lookup(km, "shift shift")?.id).toBe("SearchEverywhere");
  });
  it("Tern-only actions keep a working shortcut under the real keymap", () => {
    const km = buildKeymap(eff);
    const missing = km.filter((a) => a.id.startsWith("Tern.") && a.id !== "Tern.ToggleTheme" && a.keys.length === 0).map((a) => a.id);
    expect(km.find((a) => a.id === "ShowSettings")!.keys.length).toBeGreaterThan(0);
    expect(missing).toEqual([]);
  });
  it("never binds one shortcut to two actions", () => {
    const seen = new Map<string, string>();
    for (const a of buildKeymap(eff)) for (const k of a.keys) {
      expect(seen.has(k), `${k}: ${seen.get(k)} vs ${a.id}`).toBe(false);
      seen.set(k, a.id);
    }
  });
});
