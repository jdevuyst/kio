// End-to-end smoke tests for the Kio extension. Run inside a
// real VS Code instance via `@vscode/test-electron`.
//
// The assertions are layered the same way the extension is:
//
//   1. Activation — the extension loads without throwing on any
//      `.kio` file open.
//   2. TextMate floor — the bundled grammar registers and paints
//      on file open. We verify this via the language id and the
//      Markdown TextMate test (`getSemanticTokens` would return
//      tree-sitter output, not TextMate; we just check the
//      language id resolves).
//   3. Tree-sitter overlay — `vscode.executeDocumentSemanticTokensProvider`
//      returns a non-empty token set, proving the provider
//      registered and the WASM loaded.
//   4. LSP client — the extension spawns the configured
//      `kio.server.path` (a mock LSP server in this test) and
//      surfaces its `publishDiagnostics` notifications in VS
//      Code's diagnostic registry.
//
// `runTest.ts` writes `.vscode/settings.json` in the launch
// workspace with `kio.server.path` pointing at
// `fixtures/mock-lsp.js`, so when the extension activates on the
// first `.kio` open it spawns the mock and the publishDiagnostics
// path becomes observable.

import * as assert from "node:assert";
import * as fs from "node:fs";
import * as path from "node:path";
import * as vscode from "vscode";

// Initial server configuration for this launch — see `runTest.ts`.
const MODE = process.env.VSCODE_KIO_E2E_MODE ?? "mock";

suite("Kio extension — isolated native tooling", () => {
  test("built-in AI features are disabled", () => {
    assert.strictEqual(vscode.workspace.getConfiguration("chat").get("disableAIFeatures"), true);
    for (const id of ["GitHub.copilot", "GitHub.copilot-chat"]) {
      assert.notStrictEqual(vscode.extensions.getExtension(id)?.isActive, true, id);
    }
  });
});

function workspaceDir(): string {
  const dir = process.env.VSCODE_KIO_TEST_WORKSPACE;
  assert.ok(
    dir !== undefined && dir !== "",
    "VSCODE_KIO_TEST_WORKSPACE must be set by runTest.ts",
  );
  return dir;
}

async function openFixture(name: string): Promise<vscode.TextDocument> {
  const fixturePath = path.join(workspaceDir(), name);
  const uri = vscode.Uri.file(fixturePath);
  const doc = await vscode.workspace.openTextDocument(uri);
  await vscode.window.showTextDocument(doc);
  return doc;
}

type DecodedSemanticToken = {
  text: string;
  type: number;
  line: number;
  character: number;
};

function decodedSemanticTokens(
  doc: vscode.TextDocument,
  tokens: vscode.SemanticTokens,
): DecodedSemanticToken[] {
  const decoded: DecodedSemanticToken[] = [];
  let line = 0;
  let character = 0;
  for (let offset = 0; offset < tokens.data.length; offset += 5) {
    const lineDelta = tokens.data[offset];
    const charDelta = tokens.data[offset + 1];
    const length = tokens.data[offset + 2];
    const type = tokens.data[offset + 3];
    if (lineDelta === 0) {
      character += charDelta;
    } else {
      line += lineDelta;
      character = charDelta;
    }
    decoded.push({
      text: doc.getText(
        new vscode.Range(line, character, line, character + length),
      ),
      type,
      line,
      character,
    });
  }
  return decoded;
}

function semanticTokenTypeAt(
  doc: vscode.TextDocument,
  decoded: DecodedSemanticToken[],
  needle: string,
  withinNeedle = 0,
): number | undefined {
  const needleOffset = doc.getText().indexOf(needle);
  assert.ok(needleOffset >= 0, `fixture contains ${needle}`);
  const expected = doc.positionAt(needleOffset + withinNeedle);
  return decoded.find(
    (token) =>
      token.line === expected.line && token.character === expected.character,
  )?.type;
}

/// Poll `predicate` every 100ms until it returns true or `timeoutMs`
/// elapses. Throws if the timeout fires.
async function waitFor(
  predicate: () => boolean,
  timeoutMs: number,
  description: string,
): Promise<void> {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    if (predicate()) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.fail(`timed out after ${timeoutMs}ms waiting for: ${description}`);
}

async function completeEditorRequest<T>(
  request: () => Thenable<T>,
  version: () => number,
  deadline: number,
  pause: () => Promise<void> = () => new Promise((resolve) => setTimeout(resolve, 100)),
  now: () => number = Date.now,
): Promise<T> {
  const expectedVersion = version();
  for (;;) {
    try {
      const result = await request();
      assert.strictEqual(version(), expectedVersion, "the action request uses an unchanged document");
      return result;
    } catch (error) {
      // Editor invalidation can cancel a request while the document opens
      // or its applied edit propagates. Cancellation is not an empty result.
      const canceled = error instanceof vscode.CancellationError
        || (error instanceof Error && error.name === "Canceled" && error.message === "Canceled");
      if (!canceled || now() >= deadline) throw error;
      await pause();
    }
  }
}

// The activation / highlighting floor is server-independent, so it runs
// in the mock launch only rather than three times over.
if (MODE === "mock")
suite("Kio extension — activation & highlighting", () => {
  test("a .kio file resolves to the kio language id", async () => {
    const doc = await openFixture("minimal.kio");
    assert.strictEqual(doc.languageId, "kio");
  });

  test("Kio-family variant files resolve to the kio language id", async () => {
    for (const fixture of [
      "signature.sig.kio",
      "dependency.dep.kio",
      "dependency.lock.kio",
    ]) {
      const doc = await openFixture(fixture);
      assert.strictEqual(doc.languageId, "kio", fixture);
    }
  });

  test("semantic tokens provider classifies UFCS roles in both directions", async () => {
    const doc = await openFixture("highlight.kio");
    await vscode.extensions.getExtension("kio-lang.kio")!.activate();
    const tokens = (await vscode.commands.executeCommand(
      "vscode.provideDocumentSemanticTokens",
      doc.uri,
    )) as vscode.SemanticTokens | undefined;
    assert.ok(tokens, "expected SemanticTokens object");
    const decoded = decodedSemanticTokens(doc, tokens);
    const typesFor = (text: string): number[] =>
      decoded.filter((token) => token.text === text).map((token) => token.type);

    // Legend positions are fixed by `SEMANTIC_KINDS` in extension.ts:
    // macro=1, type=2, variable=3, operator=4, function=11.
    assert.strictEqual(semanticTokenTypeAt(doc, decoded, "Box.get"), 2);
    assert.strictEqual(semanticTokenTypeAt(doc, decoded, "_Box.get"), 2);
    assert.strictEqual(
      semanticTokenTypeAt(doc, decoded, "get[A](Box", "get[".length),
      2,
    );
    assert.strictEqual(
      semanticTokenTypeAt(
        doc,
        decoded,
        "get[_A](_Box",
        "get[".length,
      ),
      2,
    );
    assert.ok(
      typesFor("receiver").filter((type) => type === 3).length >= 8,
      "inserted and ordinary receiver uses remain variables",
    );
    assert.ok(typesFor("pick").includes(11), "ordinary UFCS callee is a function");
    assert.deepStrictEqual(typesFor("member"), [11, 11]);
    assert.deepStrictEqual(typesFor("transform"), [1, 1, 1]);
    assert.deepStrictEqual(typesFor("_transform"), [1, 1]);
    for (const arrow of [".>", ".>>", ".<", ".<<"]) {
      assert.ok(
        typesFor(arrow).every((type) => type === 4),
        `${arrow} must be an operator`,
      );
      assert.ok(typesFor(arrow).length > 0, `${arrow} must be tokenized`);
    }
  });

  test("macro completion snippet omits the optional whole prefix list by default", async () => {
    for (const prefix of ["", "(value)", "(left, right)"]) {
      const doc = await vscode.workspace.openTextDocument({ language: "kio", content: "" });
      const editor = await vscode.window.showTextDocument(doc);
      try {
        assert.strictEqual(await editor.insertSnippet(new vscode.SnippetString("record${1} { ${2} }$0")), true);
        assert.strictEqual(doc.getText(), "record {  }");
        if (prefix) {
          assert.strictEqual(await editor.edit((edit) => edit.insert(editor.selection.active, prefix)), true);
          assert.strictEqual(doc.getText(), `record${prefix} {  }`);
        }
      } finally { await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor"); }
    }
  });

  test("macro calls follow lexical scope and import edits without a language server", async () => {
    const source = "mod source; import helpers {macro make as choose; macro x1; macro x0} fn run() { choose(()); .(choose: . -> .) { choose(()) }; .x. { x1(()); x0(()) }; ((choose))(()); (,choose,)(()); (,,(choose),,,)(()); choose[A](())[B](()); receiver.>choose[A](()); choose(())(()) { () }; x1(()) }";
    const doc = await vscode.workspace.openTextDocument({ language: "kio", content: source });
    await vscode.window.showTextDocument(doc);
    await vscode.extensions.getExtension("kio-lang.kio")!.activate();
    const read = async () => {
      const tokens = await vscode.commands.executeCommand<vscode.SemanticTokens>("vscode.provideDocumentSemanticTokens", doc.uri);
      assert.ok(tokens);
      return decodedSemanticTokens(doc, tokens);
    };
    const assertKinds = async (macro: number) => {
      const tokens = await read();
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "{ choose", 2), macro);
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "{ choose(()) };", 2), 11);
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "((choose", 2), macro);
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "(,choose,", 2), macro);
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "(,,(choose", 4), macro);
      for (const marker of ["; choose[A]", ".>choose[A]", "; choose(())(())"]) {
        assert.strictEqual(semanticTokenTypeAt(doc, tokens, marker, marker.indexOf("choose")), macro);
      }
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "; x0", 2), 11);
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "{ x1", 2), 11);
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "; x1", 2), 1);
    };
    const replace = async (before: string, after: string) => {
      const at = doc.getText().indexOf(before);
      assert.ok(at >= 0);
      const edit = new vscode.WorkspaceEdit();
      edit.replace(doc.uri, new vscode.Range(doc.positionAt(at), doc.positionAt(at + before.length)), after);
      assert.strictEqual(await vscode.workspace.applyEdit(edit), true);
    };
    try {
      await assertKinds(1);
      await replace("macro make", "      make");
      const ordinary = await read();
      assert.strictEqual(semanticTokenTypeAt(doc, ordinary, "{ choose", 2), 11);
      assert.strictEqual(semanticTokenTypeAt(doc, ordinary, "((choose", 2), 11);
      assert.strictEqual(semanticTokenTypeAt(doc, ordinary, "(,choose,", 2), 11);
      assert.strictEqual(semanticTokenTypeAt(doc, ordinary, "(,,(choose", 4), 11);
      for (const marker of ["; choose[A]", ".>choose[A]", "; choose(())(())"]) {
        assert.strictEqual(semanticTokenTypeAt(doc, ordinary, marker, marker.indexOf("choose")), 11);
      }
      await replace("      make as choose", "macro make as choose");
      await assertKinds(1);
    } finally { await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor"); }
  });

  test("macro UFCS callees retain their role beside grouped tuple receivers", async () => {
    const source = `mod source; import helpers {macro call}
fn run(left: ., right: .) {
 (left, right).>call(()); (left, right).>>call(());
 call(()).<(left, right); call(()).<<(left, right);
 ((left, right)).>((call))(())
}
fn shadow(call: . -> ., left: ., right: .) { (left, right).>call(()) }`;
    const doc = await vscode.workspace.openTextDocument({ language: "kio", content: source });
    await vscode.window.showTextDocument(doc);
    await vscode.extensions.getExtension("kio-lang.kio")!.activate();
    try {
      const result = await vscode.commands.executeCommand<vscode.SemanticTokens>("vscode.provideDocumentSemanticTokens", doc.uri);
      assert.ok(result);
      const tokens = decodedSemanticTokens(doc, result);
      for (const marker of [".>call", ".>>call", "\n call", "; call", "((call"]) {
        const offset = marker.indexOf("call");
        assert.strictEqual(semanticTokenTypeAt(doc, tokens, marker, offset), 1, marker);
      }
      assert.strictEqual(semanticTokenTypeAt(doc, tokens, "{ (left, right).>call", 17), 11);
    } finally { await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor"); }
  });

  test("semantic tokens provider handles Kio-family variant files", async () => {
    for (const fixture of [
      "signature.sig.kio",
      "dependency.dep.kio",
      "dependency.lock.kio",
    ]) {
      const doc = await openFixture(fixture);
      await vscode.extensions.getExtension("kio-lang.kio")!.activate();
      const tokens = (await vscode.commands.executeCommand(
        "vscode.provideDocumentSemanticTokens",
        doc.uri,
      )) as vscode.SemanticTokens | undefined;
      assert.ok(tokens, `expected SemanticTokens object for ${fixture}`);
      assert.ok(tokens.data.length > 0, `expected non-empty token data for ${fixture}`);
    }
  });

  async function closeFixture(doc: vscode.TextDocument, name: string) {
    if (doc.isClosed) return;
    if (vscode.window.activeTextEditor?.document !== doc) {
      await vscode.window.showTextDocument(doc);
    }
    await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor");
    await waitFor(() => doc.isClosed, 5_000, `closing fixture ${name}`);
  }

  const structuralFixtures = [
    ...JSON.parse(fs.readFileSync(
      path.resolve(__dirname, "../../fixtures/structural-highlighting.json"), "utf8")),
    ...JSON.parse(fs.readFileSync(
      path.resolve(__dirname, "../../../../tree-sitter-kio/test/structural.json"), "utf8")),
    ...JSON.parse(fs.readFileSync(
      path.resolve(__dirname, "../../../../tree-sitter-kio/test/documentation.json"), "utf8")),
  ] as Array<{
    name: string;
    source: string;
    lineLocalNeutral?: string[];
    targets: Array<{ start: number; end: number; text: string; kind: string; vscodeKind?: string; vscodeTargets?: Array<{ start: number; end: number; kind: string }> }>;
  }>;
  const structuralKinds: Record<string, number> = {
    "keyword.control": 0,
    "keyword.declaration": 0,
    "entity.name.macro": 1,
    "entity.name.type": 2,
    "identifier": 3,
    "variable.parameter": 9,
    "entity.name.module": 10,
    "entity.name.function": 11,
    "operator.user": 4,
    "operator.builtin": 4,
    "punctuation.bracket": 8,
    "punctuation.separator": 8,
    "slot": 0,
    "comment.line": 7,
    "comment.doc": 7,
    "comment.doc.reference": 3,
    "comment.doc.directive": 0,
    "comment.doc.fence": 0,
    "comment.doc.code": 5,
    "comment.doc.heading": 0,
    "comment.doc.strong": 5,
    "comment.doc.emphasis": 5,
    "comment.doc.marker": 8,
    "comment.doc.link": 5,
    "comment.doc.attribute": 0,
    "literal.number": 6,
    "literal.bool": 6,
    "literal.string": 5,
  };
  const docStyling = JSON.parse(fs.readFileSync(
    path.resolve(__dirname, "../../../../tree-sitter-kio/test/documentation-styling.json"), "utf8")) as Array<{
      name: string; source: string; targets: Array<{ text: string; kind: string }>;
    }>;
  for (const fixture of docStyling) {
    test(`bundled documentation styling: ${fixture.name}`, async () => {
      const doc = await vscode.workspace.openTextDocument({ language: "kio", content: fixture.source });
      try {
        await vscode.window.showTextDocument(doc);
        const tokens = await vscode.commands.executeCommand<vscode.SemanticTokens>("vscode.provideDocumentSemanticTokens", doc.uri);
        assert.ok(tokens, fixture.name);
        const decoded = decodedSemanticTokens(doc, tokens).map((token) => {
          const start = doc.offsetAt(new vscode.Position(token.line, token.character));
          return { start, end: start + token.text.length, kind: token.type };
        });
        assert.ok(fixture.targets.length > 0, `${fixture.name}: missing styling targets`);
        for (const target of fixture.targets) {
          assert.ok(target.text.length > 0, `${fixture.name}: empty styling target for ${target.kind}`);
          const start = doc.getText().indexOf(target.text);
          assert.ok(start >= 0, `${fixture.name}: target exists`);
          for (let index = start; index < start + target.text.length; index++) {
            assert.ok(decoded.some((token) => token.start <= index && index < token.end && token.kind === structuralKinds[target.kind]),
              `${fixture.name}: ${target.text} at ${index} has ${target.kind}`);
          }
        }
      } finally {
        await closeFixture(doc, fixture.name);
      }
    });
  }
  for (const fixture of structuralFixtures) {
    test(`semantic tokens preserve structural roles: ${fixture.name}`, async () => {
      const failures: string[] = [];
      const doc = await vscode.workspace.openTextDocument({ language: "kio", content: fixture.source });
      try {
        await vscode.window.showTextDocument(doc);
        const documentSource = doc.getText();
        const eol = doc.eol === vscode.EndOfLine.CRLF ? "\r\n" : "\n";
        assert.strictEqual(documentSource, fixture.source.replace(/\r\n|\r|\n/g, eol),
          `${fixture.name}: editor document preserves source apart from its line endings`);
        // The editor normalizes mixed EOLs; compare exact spans in its document,
        // while the standalone parser fixtures retain their original byte spans.
        const documentOffset = (offset: number): number => {
          const lines = fixture.source.slice(0, offset).split(/\r\n|\r|\n/);
          return doc.offsetAt(new vscode.Position(lines.length - 1, lines.at(-1)!.length));
        };
        const tokens = (await vscode.commands.executeCommand(
          "vscode.provideDocumentSemanticTokens", doc.uri,
        )) as vscode.SemanticTokens | undefined;
        assert.ok(tokens, `${fixture.name}: expected SemanticTokens`);
        const decoded = decodedSemanticTokens(doc, tokens).map((token) => {
          const start = doc.offsetAt(new vscode.Position(token.line, token.character));
          return { start, end: start + token.text.length, type: token.type };
        });
        for (const target of fixture.targets) {
          const label = `${fixture.name}:${target.start} ${target.text}`;
          assert.strictEqual(fixture.source.slice(target.start, target.end), target.text, label);
          const start = documentOffset(target.start), end = documentOffset(target.end);
          assert.strictEqual(documentSource.slice(start, end), target.text, label);
          const expectedKind = target.vscodeKind ?? target.kind;
          assert.notStrictEqual(structuralKinds[expectedKind], undefined, expectedKind);
          const actual = decoded.filter((token) => token.start < end && start < token.end);
          if (target.vscodeTargets) {
            assert.deepStrictEqual(actual, target.vscodeTargets.map((part) => ({
              start: documentOffset(part.start), end: documentOffset(part.end), type: structuralKinds[part.kind],
            })), `${label}: full-context Kio refinement of the query's code-body floor`);
            continue;
          }
          if (fixture.lineLocalNeutral?.includes(target.text)) {
            assert.ok(actual.length === 1 && actual[0].type === structuralKinds["comment.doc"] && actual[0].start <= start && actual[0].end >= end,
              `${label}: line-local literal fallback stays neutral`);
            continue;
          }
          if (actual.length !== 1 || actual[0].start !== start ||
            actual[0].end !== end || actual[0].type !== structuralKinds[expectedKind]) {
            failures.push(`${label}: expected ${expectedKind}, received ${JSON.stringify(actual)}`);
          }
        }
        assert.deepStrictEqual(failures, [], failures.join("\n"));
      } finally {
        await closeFixture(doc, fixture.name);
      }
    });
  }

  test("semantic tokens retain roles across incremental delimiter and keyword edits", async () => {
    const source = "mod source; import helpers {macro if} fn run() { id[[*F] F[.] -> F[.]] }";
    const doc = await vscode.workspace.openTextDocument({ language: "kio", content: source });
    await vscode.window.showTextDocument(doc);
    const read = async () => {
      const tokens = await vscode.commands.executeCommand<vscode.SemanticTokens>(
        "vscode.provideDocumentSemanticTokens", doc.uri);
      assert.ok(tokens);
      return decodedSemanticTokens(doc, tokens);
    };
    assert.ok((await read()).some((token) => token.text === "F" && token.type === 9));
    const replace = async (before: string, after: string) => {
      const start = doc.getText().indexOf(before);
      assert.ok(start >= 0, before);
      const edit = new vscode.WorkspaceEdit();
      edit.replace(doc.uri, new vscode.Range(doc.positionAt(start), doc.positionAt(start + before.length)), after);
      assert.strictEqual(await vscode.workspace.applyEdit(edit), true);
    };
    await replace("id[[*F] F[.] -> F[.]]", "id([* let(x) *])");
    assert.ok((await read()).some((token) => token.text === "let" && token.type === 11));
    await replace("let(x)", "if(x) { x } else { x }");
    assert.ok((await read()).some((token) => token.text === "if" && token.type === 1));
    assert.ok((await read()).some((token) => token.text === "else" && token.type === 0));
    await replace("if(x) { x } else { x }", "ordinary(x)");
    assert.ok((await read()).some((token) => token.text === "ordinary" && token.type === 11));
    await replace("id([* ordinary(x) *])", "id[[*F] F[.] -> F[.]]");
    assert.ok((await read()).some((token) => token.text === "F" && token.type === 9));
    await replace("id[[*F] F[.] -> F[.]]", "id(recur)");
    assert.ok((await read()).some((token) => token.text === "recur" && token.type === 3));
    await replace("recur", "recur(poly)");
    assert.ok((await read()).some((token) => token.text === "recur" && token.type === 11));
    assert.ok((await read()).some((token) => token.text === "poly" && token.type === 3));
    await replace("recur(poly)", "recur(poly) again(x)");
    assert.ok((await read()).some((token) => token.text === "recur" && token.type === 0));
    assert.ok((await read()).some((token) => token.text === "poly" && token.type === 0));
    await replace("recur(poly) again(x)", "recur(poly)");
    assert.ok((await read()).some((token) => token.text === "recur" && token.type === 11));
    assert.ok((await read()).some((token) => token.text === "poly" && token.type === 3));
    const balanced = "mod probe; fn run() { .x. { x1 } pub(probe) fn neighbor() { () } }";
    await replace(doc.getText(), balanced);
    assert.ok((await read()).some((token) => token.text === "neighbor" && token.type === 3));
    await replace(balanced, balanced.slice(0, -2));
    assert.ok((await read()).some((token) => token.text === "neighbor" && token.type === 11));
    await replace(doc.getText(), balanced);
    assert.ok((await read()).some((token) => token.text === "neighbor" && token.type === 3));
  });
});

if (MODE === "mock")
suite("Kio extension — LSP client", () => {
  test("publishDiagnostics from the language server reach the editor", async () => {
    const doc = await openFixture("minimal.kio");
    // The mock server (see `fixtures/mock-lsp.js`) publishes one
    // diagnostic per didOpen notification with `source: "mock-lsp"`
    // and a fixed message. Wait for the language client to
    // initialize and forward the diagnostic.
    await waitFor(
      () => {
        const diags = vscode.languages.getDiagnostics(doc.uri);
        return diags.some((d) => d.source === "mock-lsp");
      },
      // 15s timeout: the language client's handshake takes a few
      // hundred ms in CI, but the first activation also has to
      // spin up the tree-sitter WASM concurrently. A generous
      // budget covers both without making a regression sit on a
      // 30s default Mocha timeout.
      15_000,
      "mock-lsp diagnostic to appear on minimal.kio",
    );
    const diags = vscode.languages
      .getDiagnostics(doc.uri)
      .filter((d) => d.source === "mock-lsp");
    assert.strictEqual(diags.length, 1);
    assert.strictEqual(
      diags[0]!.message,
      "mock diagnostic from the test harness",
    );
    assert.strictEqual(diags[0]!.severity, vscode.DiagnosticSeverity.Error);
  });
});

// The mock above proves the editor renders what a server publishes. It
// cannot prove the extension and the real server agree on how to start
// one — the mock answers whatever it is asked. This launch spawns the
// actual `kio lsp` against a real package and waits for its verdict.
if (MODE === "real")
suite("Kio extension — real kio lsp", () => {
  async function nativeHovers(doc: vscode.TextDocument, at: vscode.Position): Promise<vscode.Hover[]> {
    const deadline = Date.now() + 20_000;
    do {
      const hovers = await completeEditorRequest(() => vscode.commands.executeCommand<vscode.Hover[]>(
        "vscode.executeHoverProvider", doc.uri, at,
      ), () => doc.version, deadline);
      if (hovers?.length) return hovers;
      await new Promise(resolve => setTimeout(resolve, 100));
    } while (Date.now() < deadline);
    assert.fail("the native hover provider responds for the valid fixture");
  }

  function createProbeSources(name: string): string {
    const root = path.join(workspaceDir(), name);
    const src = path.join(root, "src");
    fs.mkdirSync(root);
    fs.mkdirSync(src);
    fs.writeFileSync(path.join(root, "probe.pkg.kio"), "pkg probe;\n");
    return src;
  }

  test("composed hover and inlay types keep each provider's written binders", async () => {
    const src = createProbeSources("composed-binders");
    for (const [module, binder] of [["left", "Left"], ["rite", "Rite"]]) {
      fs.writeFileSync(path.join(src, `${module}.kio`),
        `mod ${module};\npub fn make[${binder}](value: ${binder}) -> [${binder}] ${binder} -> ${binder} { .[Item](inner: Item) -> Item { inner } }\n`);
    }
    const source = "mod main;\nimport left as l;\nimport rite as r;\n"
      + "pub fn run() -> . {\n"
      + "  let forward = (l.make(()), r.make(()));\n"
      + "  let backward = (r.make(()), l.make(()));\n"
      + "  let _ = forward;\n  let _ = backward;\n  ()\n}\n";
    fs.writeFileSync(path.join(src, "main.kio"), source);
    const doc = await openFixture("composed-binders/src/main.kio");
    const expected = [
      "([Left] Left -> Left) & ([Rite] Rite -> Rite)",
      "([Rite] Rite -> Rite) & ([Left] Left -> Left)",
    ];
    for (const [index, name] of ["forward", "backward"].entries()) {
      const at = doc.positionAt(source.lastIndexOf(name));
      const hovers = await nativeHovers(doc, at);
      assert.deepStrictEqual(hovers.flatMap((hover) => hover.contents.map((content) =>
        typeof content === "string" ? content : content.value)), [`\`\`\`kio\n${expected[index]}\n\`\`\``]);
    }
    const hints = await completeEditorRequest(() => vscode.commands.executeCommand<vscode.InlayHint[]>(
      "vscode.executeInlayHintProvider", doc.uri,
      new vscode.Range(doc.positionAt(0), doc.positionAt(source.length)),
    ), () => doc.version, Date.now() + 5_000);
    assert.ok(Array.isArray(hints), "the native inlay provider completes");
    for (const type of expected) {
      assert.ok(hints.some((hint) => hint.label === `: ${type}`), `inlay type ${type}`);
    }
    assert.ok(!vscode.languages.getDiagnostics(doc.uri).some((diagnostic) =>
      diagnostic.source === "kio" && diagnostic.severity === vscode.DiagnosticSeverity.Error));
  });

  test("forward UFCS completion uses the current receiver and replaces the whole name", async () => {
    const fixture = "ufcs-completion";
    const src = createProbeSources(fixture);
    const header = "mod main; host type A; host type B; host fn first(x: A, y: B) -> B; host fn last(x: B, y: A) -> B; ";
    const prefix = header + "fn test(a: A, b: B) -> B { a";
    const original = prefix + ".>first(b) }\n";
    fs.writeFileSync(path.join(src, "main.kio"), original);
    const doc = await openFixture(fixture + "/src/main.kio");
    const editor = await vscode.window.showTextDocument(doc);
    await nativeHovers(doc, doc.positionAt(original.lastIndexOf("first")));
    for (const [operator, valid, wrong] of [[".>", "first", "last"], [".>>", "last", "first"]] as const) {
      const text = prefix + operator + "partword(b) }\n";
      const whole = new vscode.Range(doc.positionAt(0), doc.positionAt(doc.getText().length));
      assert.ok(await editor.edit(edit => edit.replace(whole, text)));
      const start = prefix.length + operator.length;
      const result = await completeEditorRequest(() => vscode.commands.executeCommand<vscode.CompletionList>(
        "vscode.executeCompletionItemProvider", doc.uri, doc.positionAt(start + 2),
      ), () => doc.version, Date.now() + 20_000);
      assert.ok(result);
      const item = result.items.find(item => item.label === valid);
      assert.ok(item, valid);
      assert.ok(!result.items.some(item => item.label === wrong), wrong);
      assert.ok(item.range);
      const range = item.range instanceof vscode.Range ? item.range : item.range.replacing;
      assert.strictEqual(doc.getText(range), "partword");
      assert.ok(typeof item.insertText === "string");
      const inserted = item.insertText;
      assert.ok(await editor.edit(edit => edit.replace(range, inserted)));
      assert.strictEqual(doc.getText(), text.replace("partword", valid));
    }
  });

  test("operator operand completion follows an unsaved provider edit", async () => {
    const src = createProbeSources("operator-operand-completion");
    const providerSource = "mod ops; host type A; host type B;\n"
      + "pub pure fn choose(left: B, next: . -> A) -> B { let _ = next(); left }\n"
      + "pub op _ @@ ._ { impl choose }\n";
    fs.writeFileSync(path.join(src, "ops.kio"), providerSource);
    const source = "mod main; import ops { type A; type B; op _ @@ ._ }\n"
      + "fn run(candidate_a: A, candidate_b: B) -> B { candidate_b @@ candidate_a }\n";
    fs.writeFileSync(path.join(src, "main.kio"), source);
    const provider = await vscode.workspace.openTextDocument(vscode.Uri.file(path.join(src, "ops.kio")));
    const consumer = await openFixture("operator-operand-completion/src/main.kio");
    const editor = await vscode.window.showTextDocument(consumer);
    const version = consumer.version;
    const cursor = consumer.positionAt(source.lastIndexOf("candidate_a") + "candidate_".length);
    await nativeHovers(consumer, cursor);
    // Hover can answer before the initial package analysis has resolved the operator.
    await waitFor(
      () => vscode.languages.getDiagnostics(consumer.uri).some((diagnostic) =>
        diagnostic.source === "kio" && diagnostic.severity === vscode.DiagnosticSeverity.Warning
          && consumer.getText(diagnostic.range) === "run"),
      20_000,
      "initial unused function warning for run",
    );
    const operand = async (wanted: string) => {
      const result = await completeEditorRequest(() => vscode.commands.executeCommand<vscode.CompletionList>(
        "vscode.executeCompletionItemProvider", consumer.uri, cursor,
      ), () => consumer.version, Date.now() + 20_000);
      assert.ok(result);
      const locals = result.items.filter(item => item.label === "candidate_a" || item.label === "candidate_b");
      assert.deepStrictEqual(locals.map(item => item.label), [wanted]);
      return locals[0]!;
    };

    await operand("candidate_a");
    const typeAt = providerSource.indexOf(". -> A") + ". -> ".length;
    const edit = new vscode.WorkspaceEdit();
    edit.replace(provider.uri, new vscode.Range(provider.positionAt(typeAt), provider.positionAt(typeAt + 1)), "B");
    assert.ok(await vscode.workspace.applyEdit(edit));
    assert.ok(provider.isDirty);
    assert.strictEqual(consumer.version, version);

    const item = await operand("candidate_b");
    assert.ok(item.range);
    const range = item.range instanceof vscode.Range ? item.range : item.range.replacing;
    assert.strictEqual(consumer.getText(range), "candidate_a");
    assert.ok(typeof item.insertText === "string");
    const inserted = item.insertText;
    assert.ok(await editor.edit(change => change.replace(range, inserted)));
    assert.strictEqual(consumer.getText(), source.replace("@@ candidate_a", "@@ candidate_b"));
  });

  test("recursive annotation completion removes the implied continuation mode", async () => {
    for (const [name, annotations, canonical] of [
      ["single-line", "cont, ", "escape"],
      ["multiline", "cont, // 😀 keep\n ", " // 😀 keep\n escape"],
    ]) {
      const fixture = `recursive-completion-${name}`;
      const src = createProbeSources(fixture);
      fs.writeFileSync(path.join(src, "support.kio"),
        "mod support; host fn drive[S][R](step: ((S -> R) & S) -> (S | R), state: S) -> R;\n");
      const source = `mod main; import support as host; pub rec(host.drive) fn again(x: .) { let callback = .() -> . { recur(${annotations}) again(x) }; callback() }\n`;
      fs.writeFileSync(path.join(src, "main.kio"), source);
      const doc = await openFixture(`${fixture}/src/main.kio`);
      const errors = (): vscode.Diagnostic[] => vscode.languages.getDiagnostics(doc.uri)
        .filter((diagnostic) => diagnostic.source === "kio"
          && diagnostic.severity === vscode.DiagnosticSeverity.Error);
      await waitFor(() => errors().length > 0, 20_000, "recursive annotation diagnostic");
      const position = doc.positionAt(source.indexOf(") again(x)"));
      const result = await completeEditorRequest(() =>
        vscode.commands.executeCommand<vscode.CompletionList>(
          "vscode.executeCompletionItemProvider", doc.uri, position,
        ), () => doc.version, Date.now() + 20_000);
      assert.ok(result);
      assert.deepStrictEqual(result.items.map((item) => typeof item.label === "string" ? item.label : item.label.label), ["escape"]);
      const item = result.items[0]!;
      assert.ok(typeof item.insertText === "string");
      assert.ok(item.range);
      const range = item.range instanceof vscode.Range ? item.range : item.range.replacing;
      assert.ok(range.isSingleLine, "the primary completion edit is confined to the cursor line");
      if (name === "multiline") assert.ok(item.additionalTextEdits?.length);
      const editor = await vscode.window.showTextDocument(doc);
      editor.selection = new vscode.Selection(position, position);
      await vscode.commands.executeCommand("editor.action.triggerSuggest");
      const deadline = Date.now() + 5_000;
      while (doc.getText() === source && Date.now() < deadline) {
        await vscode.commands.executeCommand("acceptSelectedSuggestion");
        if (doc.getText() === source) await new Promise((resolve) => setTimeout(resolve, 100));
      }
      assert.strictEqual(doc.getText(), source.replace(`recur(${annotations})`, `recur(${canonical})`));
      await waitFor(() => errors().length === 0, 20_000, "canonical escape completion reanalysis");
      const after = await completeEditorRequest(() =>
        vscode.commands.executeCommand<vscode.CompletionList>(
          "vscode.executeCompletionItemProvider", doc.uri,
          doc.positionAt(doc.getText().indexOf(") again(x)")),
        ), () => doc.version, Date.now() + 5_000);
      assert.ok(after);
      assert.ok(!after.items.some((candidate) => candidate.label === "cont"));
    }
  });

  test("native quick fixes apply without an AI extension and leave capability choices explicit", async () => {
    const literalSource = "mod main; pub host type Int role(i64); pub host type Narrow role(i32); "
      + "pub fn main() { let _value = 42; () }\n";
    for (const [name, source, expected, title] of [
      [
        "unused-import",
        "mod main; import support {fn helper; type Mark} pub fn main() { helper() }\n",
        "mod main; import support {fn helper} pub fn main() { helper() }\n",
        "Remove unused import",
      ],
      ["literal-int", literalSource, literalSource.replace("42", "42[Int]"), "Annotate this literal with Int"],
      ["literal-narrow", literalSource, literalSource.replace("42", "42[Narrow]"), "Annotate this literal with Narrow"],
      [
        "import",
        "mod main; import support {\n// 😀 preserve this comment\nfn hepler} pub fn main() { helper() }\n",
        "mod main; import support {\n// 😀 preserve this comment\nfn helper} pub fn main() { helper() }\n",
        "Replace with `helper`",
      ],
      [
        "module-path",
        "mod main; import supprt as chosen; pub fn main() { chosen.helper() }\n",
        "mod main; import support as chosen; pub fn main() { chosen.helper() }\n",
        "Replace module path with `support`",
      ],
      [
        "call",
        "mod main; import support as host; pub rec(host.drive) fn again(x: .) { again(x) }\n",
        "mod main; import support as host; pub rec(host.drive) fn again(x: .) { recur again(x) }\n",
        "Mark recursive call with `recur`",
      ],
      [
        "call-escape",
        "mod main; import support as host; pub rec(host.reenter) fn again(x: .) { let callback = .() -> . { again(x) }; callback() }\n",
        "mod main; import support as host; pub rec(host.reenter) fn again(x: .) { let callback = .() -> . { recur(escape) again(x) }; callback() }\n",
        "Mark recursive call with `recur(escape)`",
      ],
      [
        "escape-to-cont",
        "mod main; import support as host; rec(host.reenter) { pub fn spin(value: .) -> . { host.after(recur(escape) spin(value)) }; fn saved(value: .) -> . { host.retain(.() { recur(escape) saved(value) }) } }\n",
        "mod main; import support as host; rec(host.reenter) { pub fn spin(value: .) -> . { host.after(recur(cont) spin(value)) }; fn saved(value: .) -> . { host.retain(.() { recur(escape) saved(value) }) } }\n",
        "Correct recursive call annotations",
      ],
      [
        "qualified-head",
        "mod main; import support as support; pub fn main() { suport. // preserve member\nhelper() }\n",
        "mod main; import support as support; pub fn main() { support. // preserve member\nhelper() }\n",
        "Replace with `support`",
      ],
      [
        "nominal-import",
        "mod main; import support {type Mrk} pub fn main() { let _ = Mark.mk(()); () }\n",
        "mod main; import support {type Mark} pub fn main() { let _ = Mark.mk(()); () }\n",
        "Replace with `Mark`",
      ],
      [
        "definition",
        "mod main; pub fn again(x: .) { recur again(x) }\n",
        undefined,
        undefined,
      ],
    ] as const) {
      const relative = `native-fix-${name}`;
      const src = createProbeSources(relative);
      fs.writeFileSync(path.join(src, "support.kio"),
        "mod support; pub fn helper() { () } pub type { Mark: .; }; host fn drive[S][R](step: S -> (S | R), state: S) -> R; host fn reenter[S][R](step: ((S -> R) & S) -> (S | R), state: S) -> R; host fn after(value: .) -> .; host fn retain(callback: . -> .) -> .;\n");
      fs.writeFileSync(path.join(src, "main.kio"), source);
      const doc = await openFixture(`${relative}/src/main.kio`);
      const severity = name === "unused-import" ? vscode.DiagnosticSeverity.Warning : vscode.DiagnosticSeverity.Error;
      const diagnostics = (): vscode.Diagnostic[] => vscode.languages.getDiagnostics(doc.uri)
        .filter((diagnostic) => diagnostic.source === "kio"
          && diagnostic.severity === severity);
      await waitFor(() => diagnostics().length > 0, 20_000, `${name} diagnostic`);
      assert.strictEqual(diagnostics().length, 1);
      if (name === "unused-import" || name.startsWith("literal-")) {
        const keyword = name === "unused-import" ? "unused-import" : "literal-type-needed";
        const code = diagnostics()[0].code;
        assert.ok(typeof code === "object", `${name} has a linked code`);
        assert.strictEqual(code.value, keyword);
        assert.ok(code.target.path.endsWith(`/docs/codes/entries/${keyword}.md`));
      }
      let requestSnapshot: string | undefined;
      const actions = await completeEditorRequest(() => {
        const requestedRange = diagnostics()[0].range;
        requestSnapshot = JSON.stringify({
          uri: doc.uri.toString(),
          version: doc.version,
          range: requestedRange,
          diagnostics: diagnostics(),
        });
        return vscode.commands.executeCommand<vscode.CodeAction[]>(
          "vscode.executeCodeActionProvider", doc.uri, requestedRange,
          vscode.CodeActionKind.QuickFix.value,
        );
      }, () => doc.version, Date.now() + 5_000);
      assert.ok(Array.isArray(actions), "the native provider completes the request");
      if (expected === undefined) {
        assert.match(diagnostics()[0].message, /only allowed inside a `rec\(loop\)` function/);
        assert.deepStrictEqual(actions, [], "a function definition needs the author's loop capability");
        assert.strictEqual(doc.getText(), source);
        continue;
      }
      const action = actions.find((candidate) => candidate.title === title);
      assert.ok(action?.edit, action?.edit ? `${name}: a native edit is discoverable`
        : `${name}: a native edit is discoverable; ${JSON.stringify({
        expectedTitle: title,
        request: requestSnapshot,
        response: {
          version: doc.version,
          diagnostics: diagnostics(),
          actions: actions.map((candidate) => ({
            title: candidate.title,
            kind: candidate.kind?.value,
            command: candidate.command,
            disabled: candidate.disabled,
            edit: candidate.edit?.entries().map(([uri, edits]) => ({
              uri: uri.toString(), edits,
            })),
          })),
        },
      })}`);
      assert.strictEqual(action.kind?.value, "quickfix");
      assert.strictEqual(action.command, undefined, "applying the fix needs no command or AI service");
      assert.strictEqual(await vscode.workspace.applyEdit(action.edit), true);
      assert.strictEqual(doc.getText(), expected);
      await waitFor(() => diagnostics().length === 0, 20_000, `${name} repair reanalysis`);
    }
  });

  test("nested-call UFCS refactoring waits only for canceled editor requests", async () => {
    let tick = 0;
    const pause = async (): Promise<void> => { tick++; };
    const now = (): number => tick;
    let attempts = 0;
    const complete = await completeEditorRequest(async () => {
      if (attempts++ === 0) throw new vscode.CancellationError();
      return ["completed"];
    }, () => 1, 3, pause, now);
    assert.deepStrictEqual(complete, ["completed"]);
    assert.strictEqual(attempts, 2);
    const unrelated = new Error("provider failed");
    await assert.rejects(completeEditorRequest(async () => { throw unrelated; }, () => 1, 3, pause, now),
      (error) => error === unrelated);
    let version = 1;
    await assert.rejects(completeEditorRequest(async () => { version++; return []; }, () => version, 3, pause, now),
      /unchanged document/);
    tick = 0;
    attempts = 0;
    await assert.rejects(completeEditorRequest(async () => {
      attempts++;
      throw new vscode.CancellationError();
    }, () => 1, 3, pause, now), vscode.CancellationError);
    assert.strictEqual(attempts, 4);
    assert.strictEqual(tick, 3);
  });

  test("nested-call UFCS refactoring applies a whole imported host chain", async () => {
    const root = path.join(workspaceDir(), "ufcs-refactor");
    fs.mkdirSync(path.join(root, "src", "demo"), { recursive: true });
    fs.writeFileSync(path.join(root, "demo.pkg.kio"), "pkg demo; bridge { demo/**; }\n");
    fs.writeFileSync(path.join(root, "src", "demo/provider.kio"), "mod demo/provider; host type Text role(str); host fn string_concat(a: Text, b: Text) -> Text;\n");
    const body = 'p.string_concat("a", string_concat("b", p.string_concat("c", "d")))';
    const source = `mod demo/main; import demo/provider {type Text; fn string_concat} import demo/provider as p; pub fn run() -> Text { ${body} }\n`;
    fs.writeFileSync(path.join(root, "src", "demo/main.kio"), source);
    const doc = await openFixture("ufcs-refactor/src/demo/main.kio");
    const start = source.indexOf(body);
    const range = new vscode.Range(doc.positionAt(start), doc.positionAt(start + body.length));
    const query = (at: vscode.Range, deadline: number): Promise<vscode.CodeAction[] | undefined> =>
      completeEditorRequest(() => vscode.commands.executeCommand<vscode.CodeAction[]>(
        "vscode.executeCodeActionProvider", doc.uri, at, vscode.CodeActionKind.RefactorRewrite.value,
      ), () => doc.version, deadline);
    let action: vscode.CodeAction | undefined;
    const deadline = Date.now() + 20_000;
    while (!action && Date.now() < deadline) {
      const actions = await query(range, deadline);
      action = actions?.find((candidate) => candidate.title === "Convert nested calls to UFCS");
      if (!action) await new Promise((resolve) => setTimeout(resolve, 100));
    }
    assert.ok(action?.edit, "the current clean document offers a versioned refactoring");
    assert.strictEqual(action.kind?.value, "refactor.rewrite");
    assert.strictEqual(await vscode.workspace.applyEdit(action.edit), true);
    assert.strictEqual(doc.getText(), source.replace(body, '("d".>>p.string_concat("c").>>string_concat("b").>>p.string_concat("a"))'));
    assert.strictEqual(vscode.languages.getDiagnostics(doc.uri).length, 0);
    const again = await query(
      new vscode.Range(doc.positionAt(start), doc.positionAt(doc.getText().lastIndexOf("}"))),
      Date.now() + 5_000,
    );
    assert.ok(Array.isArray(again), "the edited document receives a completed action response");
    assert.ok(!again.some((candidate) => candidate.title === "Convert nested calls to UFCS"));
  });

  test("a type error in the package reaches the editor as a diagnostic", async () => {
    const doc = await openFixture("lsp-pkg/src/main.kio");
    const fromKio = (): vscode.Diagnostic[] =>
      vscode.languages.getDiagnostics(doc.uri).filter((d) => d.source === "kio");

    // The server debounces analysis and then typechecks the package, so
    // this is slower than the mock's canned reply. A clean file publishes
    // nothing at all, so there is no empty publish to wait on — poll for
    // the diagnostic itself.
    await waitFor(
      () => fromKio().length > 0,
      20_000,
      "a `kio` diagnostic to appear on lsp-pkg/src/main.kio",
    );

    const diags = fromKio();
    assert.strictEqual(diags.length, 1, "expected exactly one diagnostic");
    assert.strictEqual(diags[0]!.severity, vscode.DiagnosticSeverity.Error);
    const code = diags[0]!.code;
    assert.ok(typeof code === "object", "the editor receives a linked problem code");
    assert.strictEqual(code.value, "type-error");
    assert.strictEqual(code.target.scheme, "https");
    assert.ok(code.target.path.endsWith("/docs/codes/entries/type-error.md"));
    assert.match(diags[0]!.message, /type mismatch/);
  });
});

// Initial probe rejection and absence of a spawn are observed at the
// terminal notification in availability.test.ts. This real editor launch
// verifies that highlighting survives selection of the stale binary.
if (MODE === "stale")
suite("Kio extension — a kio that cannot serve LSP", () => {
  test("the extension activates and highlights with a stale compiler", async () => {
    const doc = await openFixture("lsp-pkg/src/main.kio");

    const ext = vscode.extensions.getExtension("kio-lang.kio")!;
    await ext.activate();
    const tokens = await vscode.commands.executeCommand<vscode.SemanticTokens>(
      "vscode.provideDocumentSemanticTokens", doc.uri,
    );
    assert.ok(tokens && tokens.data.length > 0, "highlighting survives the stale compiler");

    assert.strictEqual(
      vscode.languages.getDiagnostics(doc.uri).length,
      0,
      "a server that cannot serve should publish nothing",
    );

    assert.ok(ext?.isActive, "the extension should still be active");
  });
});
