// @vitest-environment jsdom
import { describe, it, expect } from "vitest";
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { forEachDiagnostic } from "@codemirror/lint";
import { LSPClient, languageServerExtensions } from "@codemirror/lsp-client";
import { javascript } from "@codemirror/lang-javascript";
import { TernWorkspace, uriOf } from "./lsp";

const bin = join(homedir(), ".tern/servers/node_modules/.bin/typescript-language-server");
const tsserver = join(homedir(), ".tern/servers/node_modules/typescript/lib/tsserver.js");
// jsdom has no layout engine; CodeMirror only needs these to exist
(Range.prototype as any).getClientRects = () => [];
(Range.prototype as any).getBoundingClientRect = () => ({ top: 0, left: 0, bottom: 0, right: 0, width: 0, height: 0 });
(Element.prototype as any).scrollIntoView = () => {};

describe.skipIf(!existsSync(bin) || !existsSync(tsserver))("TypeScript language server through our workspace + CodeMirror LSP client", () => {
  it("reports a type error as a CodeMirror diagnostic", async () => {
    const root = mkdtempSync(join(tmpdir(), "tern-lsp-"));
    writeFileSync(join(root, "tsconfig.json"), JSON.stringify({ compilerOptions: { strict: true, target: "es2022" } }));
    const file = join(root, "a.ts");
    const text = "const n: number = 'not a number'\nexport {}\n";
    writeFileSync(file, text);

    const proc = spawn(bin, ["--stdio"], { cwd: root, env: { ...process.env, PATH: `/opt/homebrew/bin:${process.env.PATH}` } });
    const handlers = new Set<(m: string) => void>();
    let buf = Buffer.alloc(0);
    proc.stdout.on("data", (d: Buffer) => {
      buf = Buffer.concat([buf, d]);
      for (;;) {
        const h = buf.indexOf("\r\n\r\n"); if (h < 0) return;
        const len = Number(/content-length: (\d+)/i.exec(buf.subarray(0, h).toString())![1]);
        if (buf.length < h + 4 + len) return;
        const msg = buf.subarray(h + 4, h + 4 + len).toString(); buf = buf.subarray(h + 4 + len);
        handlers.forEach((fn) => fn(msg));
      }
    });
    const client = new LSPClient({ rootUri: "file://" + root, timeout: 20000, workspace: (c) => new TernWorkspace(c), extensions: languageServerExtensions(), initializationOptions: undefined })
      .connect({ send: (m) => { proc.stdin.write(`Content-Length: ${Buffer.byteLength(m)}\r\n\r\n${m}`); }, subscribe: (h) => handlers.add(h), unsubscribe: (h) => handlers.delete(h) });
    await client.initializing;

    const view = new EditorView({ parent: document.body, state: EditorState.create({ doc: text, extensions: [javascript({ typescript: true }), client.plugin(uriOf(file), "typescript")] }) });
    let found = "";
    for (let i = 0; i < 100 && !found; i++) {
      await new Promise((r) => setTimeout(r, 200));
      forEachDiagnostic(view.state, (d) => { found += d.message; });
    }
    view.destroy(); client.disconnect(); proc.kill();
    expect(found).toMatch(/not assignable to type 'number'/);
  }, 40000);
});
