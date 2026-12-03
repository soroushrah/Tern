import { describe, it, expect } from "vitest";
import { fromJetBrains, buildKeymap, normalize, lookup, label, createDoubleShift } from "./keymap";
import { fuzzyFilter, fuzzyScore } from "./fuzzy";

// Minimal DOMParser-free check of the user's real overrides, as parsed values.
describe("keymap", () => {
  it("converts JetBrains keystrokes", () => {
    expect(fromJetBrains("ctrl g")).toBe("ctrl+g");
    expect(fromJetBrains("meta shift O")).toBe("meta+shift+o");
    expect(fromJetBrains("meta alt OPEN_BRACKET")).toBe("meta+alt+[");
    expect(fromJetBrains("shift shift")).toBe("shift shift");
  });
  it("applies the user's overrides (ctrl+g and meta+j select next occurrence)", () => {
    const km = buildKeymap({ SelectNextOccurrence: ["ctrl+g", "meta+j"] });
    expect(lookup(km, "meta+j")?.id).toBe("SelectNextOccurrence");
    expect(lookup(km, "ctrl+g")?.id).toBe("SelectNextOccurrence");
  });
  it("normalizes key events by physical key", () => {
    expect(normalize({ code: "KeyO", metaKey: true, shiftKey: true, ctrlKey: false, altKey: false })).toBe("meta+shift+o");
    expect(normalize({ code: "ArrowUp", metaKey: false, shiftKey: true, ctrlKey: false, altKey: true })).toBe("alt+shift+up");
    expect(normalize({ code: "ShiftLeft", metaKey: false, shiftKey: true, ctrlKey: false, altKey: false })).toBeNull();
  });
  it("formats labels", () => { expect(label("meta+shift+o")).toBe("⌘⇧O"); expect(label("shift shift")).toBe("⇧⇧"); });
  it("has no duplicate shortcuts", () => {
    const seen = new Map<string, string>();
    for (const a of buildKeymap()) for (const k of a.keys) {
      expect(seen.has(k), `${k} used by ${seen.get(k)} and ${a.id}`).toBe(false);
      seen.set(k, a.id);
    }
  });
  it("detects double shift but not shift used with another key", () => {
    let n = 0; const d = createDoubleShift(() => n++);
    d.down({ key: "Shift", repeat: false }); d.up({ key: "Shift" }, 1000);
    d.down({ key: "Shift", repeat: false }); d.up({ key: "Shift" }, 1200);
    expect(n).toBe(1);
    d.down({ key: "Shift", repeat: false }); d.down({ key: "A", repeat: false }); d.up({ key: "Shift" }, 2000);
    d.down({ key: "Shift", repeat: false }); d.up({ key: "Shift" }, 2100);
    expect(n).toBe(1);
    d.down({ key: "Shift", repeat: false }); d.up({ key: "Shift" }, 3000);
    d.down({ key: "Shift", repeat: false }); d.up({ key: "Shift" }, 3900);
    expect(n).toBe(1);
  });
});
describe("double shift after typing", () => {
  it("counts the first tap even if letters were typed just before", () => {
    let n = 0; const d = createDoubleShift(() => n++);
    d.down({ key: "a", repeat: false });
    d.down({ key: "Shift", repeat: false }); d.up({ key: "Shift" }, 1000);
    d.down({ key: "Shift", repeat: false }); d.up({ key: "Shift" }, 1150);
    expect(n).toBe(1);
  });
});
describe("fuzzy", () => {
  const files = ["app/Services/CheckoutService.php", "app/Http/Requests/CheckoutRequest.php", "tests/CheckoutTest.php", "README.md"];
  it("matches subsequences and prefers file name", () => {
    expect(fuzzyFilter(files, "cs", (f) => f)[0]).toBe("app/Services/CheckoutService.php");
    expect(fuzzyFilter(files, "readme", (f) => f)).toEqual(["README.md"]);
    expect(fuzzyScore("zzz", "README.md")).toBeNull();
  });
});
