'use strict';

/**
 * Drives `lsp-client.js` against the real `tuzo-lsp` binary, the way the
 * extension drives it — no VS Code needed, because the transport layer has no
 * `vscode` import. This is the end-to-end check that the extension's half of
 * the wiring works: open a buffer, get diagnostics, edit it clean, close it.
 *
 *   cargo build -p tuzo-lsp
 *   node .vscode/extensions/tuzo-lang-support/test/client.test.js
 *
 * `TUZO_LSP=/path/to/tuzo-lsp` overrides the binary under test.
 */

const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const { pathToFileURL } = require('url');

const { TuzoLanguageClient } = require('../lsp-client');

process.env.LC_ALL = 'C';

const REPO_ROOT = path.resolve(__dirname, '..', '..', '..', '..');
const SERVER = process.env.TUZO_LSP || path.join(REPO_ROOT, 'target', 'debug', 'tuzo-lsp');

/** Latest diagnostics per uri plus waiters, so a publish that lands before the
 *  assertion still counts. */
function createFeed() {
  const latest = new Map();
  const waiters = [];
  return {
    onDiagnostics(uri, diagnostics) {
      latest.set(uri, diagnostics);
      for (const waiter of [...waiters]) {
        if (waiter.uri !== uri || !waiter.predicate(diagnostics)) continue;
        waiters.splice(waiters.indexOf(waiter), 1);
        waiter.settle(diagnostics);
      }
    },
    waitFor(uri, predicate, timeoutMs = 20000) {
      const current = latest.get(uri);
      if (current && predicate(current)) return Promise.resolve(current);
      return new Promise((resolve, reject) => {
        const waiter = { uri, predicate, settle: null };
        const timer = setTimeout(() => {
          waiters.splice(waiters.indexOf(waiter), 1);
          reject(new Error(`timed out waiting for diagnostics on ${uri}`));
        }, timeoutMs);
        timer.unref?.();
        waiter.settle = (diagnostics) => {
          clearTimeout(timer);
          resolve(diagnostics);
        };
        waiters.push(waiter);
      });
    },
  };
}

async function main() {
  if (!fs.existsSync(SERVER)) {
    console.error(`FAIL: no server at ${SERVER} — run "cargo build -p tuzo-lsp" first (or set TUZO_LSP)`);
    process.exitCode = 1;
    return;
  }

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tuzo-lsp-vscode-'));
  const file = path.join(dir, 'probe.tuzo');
  const broken = 'int main(void) { return 0 }\n';
  fs.writeFileSync(file, broken);
  const uri = pathToFileURL(file).toString();

  const feed = createFeed();
  const logs = [];
  let refreshes = 0;
  const client = new TuzoLanguageClient({
    command: SERVER,
    args: ['--include', path.join(REPO_ROOT, 'include')],
    cwd: REPO_ROOT,
    onDiagnostics: feed.onDiagnostics,
    onLog: (text) => logs.push(text),
    onSemanticTokensRefresh: () => refreshes += 1,
  });

  try {
    // The extension's start(): initialize handshake before any document event.
    const init = await client.start({ rootUri: pathToFileURL(REPO_ROOT).toString() });
    assert.strictEqual(init.capabilities.textDocumentSync, 1, 'expected full document sync');
    assert.strictEqual(init.capabilities.documentSymbolProvider, true, 'expected an outline provider');
    assert.strictEqual(init.capabilities.definitionProvider, true, 'expected a definition provider');
    assert.strictEqual(init.capabilities.hoverProvider, true, 'expected a hover provider');
    assert.strictEqual(init.capabilities.completionProvider.resolveProvider, false, 'expected inline completions');
    assert.deepStrictEqual(
      init.capabilities.signatureHelpProvider.triggerCharacters,
      [':', '(', ',', '-'],
      'expected signature help on the keyword colon and through argument lists',
    );
    assert.deepStrictEqual(
      init.capabilities.completionProvider.triggerCharacters,
      [':', '(', ',', '-', '['],
      'expected completion on selector colons, argument lists, method prefixes, and attribute brackets',
    );
    assert.strictEqual(init.serverInfo.name, 'tuzo-lsp');
    console.log('ok  initialize handshake');

    // didOpen → publishDiagnostics with the syntax error at line 0, char 25:
    // clang's insertion-point caret sits where the `;` belongs, before the `}`.
    client.openDocument(uri, broken);
    const reported = await feed.waitFor(uri, (diagnostics) => diagnostics.length > 0);
    const first = reported[0];
    assert.strictEqual(first.severity, 1, `expected an error, got ${JSON.stringify(first)}`);
    assert.deepStrictEqual(first.range.start, { line: 0, character: 25 });
    // The editor shows a sentence: first letter uppercase. The terminal keeps
    // clang's lowercase wording (see `sentence_case` in crates/lsp/src/lib.rs).
    assert.match(first.message, /Expected ';'/);
    assert.strictEqual(first.source, 'tuzo');
    console.log(`ok  didOpen → ${reported.length} diagnostic(s): ${first.message}`);

    // A syntactically valid buffer still publishes the editor's -Wall family.
    const unused = 'int main(void) {\n    int new_value = 5;\n    return 0;\n}\n';
    client.changeDocument(uri, [{ text: unused }]);
    const warnings = await feed.waitFor(uri, (diagnostics) =>
      diagnostics.some((diagnostic) => diagnostic.message === "Unused variable 'new_value'"),
    );
    const unusedDiagnostic = warnings.find((diagnostic) => diagnostic.message === "Unused variable 'new_value'");
    assert.strictEqual(unusedDiagnostic.severity, 2, `expected a warning, got ${JSON.stringify(unusedDiagnostic)}`);
    // clang puts the caret on the identifier, not on the declaration's `int`
    // (`    int new_value` → column 8).
    assert.deepStrictEqual(unusedDiagnostic.range.start, { line: 1, character: 8 });
    console.log('ok  didChange → unused local published as a warning');

    const multipleUnused = '#include <stdio.h>\nint main(void) {\n    int first_value, used_value = 1, last_value;\n    printf("%d", used_value);\n    return 0;\n}\n';
    client.changeDocument(uri, [{ text: multipleUnused }]);
    const multipleWarnings = await feed.waitFor(uri, (diagnostics) =>
      diagnostics.some((d) => d.message === "Unused variable 'first_value'") &&
      diagnostics.some((d) => d.message === "Unused variable 'last_value'"),
    );
    assert.ok(!multipleWarnings.some((d) => d.message === "Unused variable 'used_value'"));
    assert.ok(multipleWarnings.every((d) => d.severity === 2));
    console.log('ok  didChange → known C calls preserve unused checks for multiple locals');

    // didChange with the whole buffer (full sync) clears them: the same line,
    // with the `;` before the `}`.
    client.changeDocument(uri, [{ text: 'int main(void) { return 0; }\n' }]);
    await feed.waitFor(uri, (diagnostics) => diagnostics.length === 0);
    console.log('ok  didChange (whole buffer) → diagnostics cleared');

    const matrix = 'int main(void) {\n    int a[2][4] = {10, 11,\n        12, 13, 20};\n    return a[1][0];\n}\n';
    const matrixUri = pathToFileURL(path.join(dir, 'matrix.tuzo')).toString();
    client.openDocument(matrixUri, matrix);
    const matrixWarnings = await feed.waitFor(matrixUri, (ds) => ds.some((d) => d.message.includes('[-Wmissing-braces]')));
    const braces = matrixWarnings.filter((d) => d.message.includes('[-Wmissing-braces]'));
    assert.strictEqual(braces.length, 2);
    assert.deepStrictEqual(braces[0].range, {
      start: { line: 1, character: 19 }, end: { line: 2, character: 14 },
    });
    const matrixHints = await client.inlayHints(matrixUri, {
      start: { line: 0, character: 0 }, end: { line: 5, character: 0 },
    }, { designators: true });
    const labels = matrixHints.filter((hint) => hint.label.endsWith('='));
    assert.deepStrictEqual(labels.map((hint) => hint.label), ['[0][0]=', '[0][1]=', '[0][2]=', '[0][3]=', '[1][0]=']);
    assert.deepStrictEqual(labels[4].position, { line: 2, character: 16 });
    client.closeDocument(matrixUri);
    console.log('ok  inlayHints → multidimensional initializer advances to the next row');

    const literal = '@"\u8f93\u5165 {}"';
    const call = `    NPPrintln(${literal}, 42);`;
    const formatProgram = `int main(void) {\n${call}\n    return 0;\n}\n`;
    const formatUri = pathToFileURL(path.join(dir, 'format.tuzo')).toString();
    client.openDocument(formatUri, formatProgram);
    await feed.waitFor(formatUri, (diagnostics) => diagnostics.length === 0);
    const formatStart = call.indexOf(literal);
    const formatHover = await client.hover(formatUri, { line: 1, character: formatStart + 3 });
    assert.match(formatHover?.contents?.value, /Type: NPString\n/);
    assert.match(formatHover.contents.value, /Literal content: 9 bytes/);
    assert.match(formatHover.contents.value, /static C format string/);
    assert.deepStrictEqual(formatHover.range, {
      start: { line: 1, character: formatStart },
      end: { line: 1, character: formatStart + literal.length },
    });
    console.log('ok  hover → NPString literal and static format path');
    client.changeDocument(formatUri, [{ text: formatProgram.replace(literal, '@"value=%d"') }]);
    await feed.waitFor(formatUri, (diagnostics) => diagnostics.some(
      (diagnostic) => diagnostic.severity === 1 && /unused arguments/.test(diagnostic.message),
    ));
    client.closeDocument(formatUri);
    console.log('ok  didChange → obsolete NPPrintln format rejected');

    // semanticTokens → the compiler's coloring: `main` classifies as a
    // function (type 4 in the legend), keywords stay grammar-colored.
    const tokens = await client.semanticTokensFull(uri);
    assert.ok(Array.isArray(tokens?.data) && tokens.data.length >= 5, 'expected semantic tokens');
    assert.strictEqual(tokens.data[3], 4, `expected main as function, got ${JSON.stringify(tokens.data)}`);
    console.log(`ok  semanticTokens → ${tokens.data.length / 5} token(s), main = function`);

    // The first analysis asks the client to re-pull the tokens (a fetch that
    // raced the analysis cached an empty run): one refresh per publish.
    await feed.waitFor(uri, () => refreshes > 0);
    console.log(`ok  semanticTokens refresh → ${refreshes} request(s) acknowledged`);

    // `[[deprecated]]` declarations and their uses publish LSP's Deprecated
    // tag (2); VS Code draws that tag as a strikethrough, the way clangd
    // renders a deprecated entity.
    const deprecated = '[[deprecated]] typedef int OldWidth;\nint main(void) {\n    OldWidth width = 1;\n    return width;\n}\n';
    client.changeDocument(uri, [{ text: deprecated }]);
    const tagged = await feed.waitFor(uri, (diagnostics) =>
      diagnostics.some((d) => Array.isArray(d.tags) && d.tags.includes(2)),
    );
    const struck = tagged.filter((d) => Array.isArray(d.tags) && d.tags.includes(2));
    assert.strictEqual(struck.length, 2, `expected declaration + use, got ${JSON.stringify(struck)}`);
    assert.ok(struck.some((d) => d.range.start.line === 2), 'the typedef use is tagged');
    assert.ok(struck.every((d) => d.message === "'OldWidth' is deprecated"));
    // Hint severity: the editor draws the tag's line-through alone, with no
    // squiggly underline (a warning would add one).
    assert.ok(struck.every((d) => d.severity === 4), JSON.stringify(struck));
    console.log('ok  deprecated declaration and use → Deprecated tag (strikethrough)');

    const moduleMap = path.join(dir, 'module.tuzomodmap');
    const moduleFile = path.join(dir, 'Components.htu');
    fs.writeFileSync(moduleMap, `package Acme {
  module Components { header "Components.htu" }
  module Runtime { source "member.tuzo" use Components }
}
package acme { module Runtime { source "other-member.tuzo" use Acme.Components } }
`);
    const moduleSource = `@interface Widget : tuzo_root {
@internal
    int hidden;
}
@internal
- (int)local:(int)n;
@package
- (int)shared:(int)n;
@end
`;
    fs.writeFileSync(moduleFile, moduleSource);
    const moduleUri = pathToFileURL(moduleFile).toString();
    client.openDocument(moduleUri, moduleSource);
    await feed.waitFor(moduleUri, (diagnostics) => !diagnostics.some((d) => d.severity === 1));
    for (const [line, character, description] of [
      [2, 8, /\*\*field\*\* `hidden`/],
      [4, 2, /same module only/],
      [6, 2, /same case-sensitive package/],
    ]) {
      const hover = await client.hover(moduleUri, { line, character });
      assert.match(hover?.contents?.value, description);
    }
    client.closeDocument(moduleUri);
    const memberSource = `@import Acme.Components;
int use(Widget widget) {
    return [widget shared:1];
}
`;
    const openMember = (name) => {
      const file = path.join(dir, name);
      fs.writeFileSync(file, memberSource);
      const uri = pathToFileURL(file).toString();
      client.openDocument(uri, memberSource);
      return uri;
    };
    const memberUri = openMember('member.tuzo');
    const memberDiagnostics = await feed.waitFor(memberUri, () => true);
    assert.ok(!memberDiagnostics.some((d) => d.severity === 1), JSON.stringify(memberDiagnostics));
    const moduleHover = await client.hover(memberUri, { line: 0, character: 16 });
    assert.match(moduleHover?.contents?.value, /\*\*module\*\* `Acme\.Components`/);
    const sharedMethod = await client.hover(memberUri, { line: 2, character: 20 });
    assert.match(sharedMethod?.contents?.value, /Access: `@package`/);
    const completeMembers = (uri) => client.completion(uri, { line: 2, character: 19 });
    const members = await completeMembers(memberUri);
    assert.ok(members.some((item) => item.label === 'shared:'));
    assert.ok(!members.some((item) => item.label === 'local:'));
    const signaturePosition = { line: 2, character: 26 };
    const signature = await client.signatureHelp(memberUri, signaturePosition);
    assert.match(signature?.signatures[0]?.label, /shared:/);
    const otherUri = openMember('other-member.tuzo');
    const otherDiagnostics = await feed.waitFor(otherUri, () => true);
    assert.ok(otherDiagnostics.some((d) => /@package method/.test(d.message)), JSON.stringify(otherDiagnostics));
    assert.strictEqual(await client.signatureHelp(otherUri, signaturePosition), null);
    assert.ok(!(await completeMembers(otherUri)).some((item) => item.label === 'shared:'));
    client.closeDocument(otherUri);
    client.closeDocument(memberUri);
    console.log('ok  package visibility → hover, completion, signature help, and case-sensitive diagnostics');

    // didClose clears the entry as well and must not resurrect it.
    client.closeDocument(uri);
    await feed.waitFor(uri, (diagnostics) => diagnostics.length === 0);
    console.log('ok  didClose → cleared');

    const code = await client.stop();
    assert.strictEqual(code, 0, 'clean shutdown should exit 0');
    console.log('ok  shutdown/exit → exit code 0');
  } catch (error) {
    process.exitCode = 1;
    console.error(`FAIL: ${error.stack || error.message}`);
    if (logs.length) console.error(`server log:\n${logs.join('')}`);
    client.kill();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

main().then(() => {
  if (process.exitCode !== 1) console.log('\nclient.test.js: all checks passed');
});
