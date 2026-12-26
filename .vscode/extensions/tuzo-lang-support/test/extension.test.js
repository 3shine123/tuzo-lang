'use strict';

/**
 * Verifies the extension glue in `extension.js` — settings resolution, the
 * document-event wiring, and the LSP→VS Code diagnostic conversion — without
 * VS Code: `require('vscode')` is intercepted and answered with a small stub,
 * and the document events are fired by hand. The server underneath is the real
 * `tuzo-lsp` binary, so this covers the whole path an editor takes.
 *
 *   cargo build -p tuzo-lsp
 *   node .vscode/extensions/tuzo-lang-support/test/extension.test.js
 *
 * `TUZO_LSP=/path/to/tuzo-lsp` overrides the binary (as `tuzo.serverPath`).
 */

const assert = require('assert');
const fs = require('fs');
const Module = require('module');
const os = require('os');
const path = require('path');
const { pathToFileURL } = require('url');

process.env.LC_ALL = 'C';

const REPO_ROOT = path.resolve(__dirname, '..', '..', '..', '..');
const SERVER = process.env.TUZO_LSP || path.join(REPO_ROOT, 'target', 'debug', 'tuzo-lsp');

// ---------------------------------------------------------------------------
// The `vscode` stub. Only what extension.js touches.
// ---------------------------------------------------------------------------

const warnings = [];
const outputLines = [];
/** Status bar items the fake `vscode.window` handed out, for assertions. */
const statusItems = [];
const collections = new Map();
const listeners = new Map();
const providers = new Map();
const legends = new Map();
const executedCommands = [];

const vscode = {
  DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2, Hint: 3 },
  DiagnosticTag: { Unnecessary: 1, Deprecated: 2 },
  // Semantic-tokens plumbing: the provider wraps the server's quintuplets in
  // these; the mock only needs the constructors to exist.
  SemanticTokens: class { constructor(data) { this.data = data; } },
  SemanticTokensLegend: class { constructor(tokenTypes, tokenModifiers) { this.tokenTypes = tokenTypes; this.tokenModifiers = tokenModifiers; } },
  // Inlay hints: the provider builds these from the server's hints. The enum
  // matches VS Code (Type 1, Parameter 2).
  InlayHint: class InlayHint {
    constructor(position, label, kind) {
      this.position = position;
      this.label = label;
      this.kind = kind;
    }
  },
  InlayHintKind: { Type: 1, Parameter: 2 },
  EventEmitter: class {
    constructor() { this.handlers = []; }
    get event() { return (handler) => { this.handlers.push(handler); return { dispose: () => {} }; }; }
    fire() { for (const handler of this.handlers) handler(); }
    dispose() {}
  },
  // The status bar API is top-level in VS Code (vscode.StatusBarAlignment),
  // which is how extension.js reads it.
  StatusBarAlignment: { Left: 1, Right: 2 },
  CompletionItemKind: { Text: 0, Method: 1, Function: 2, Constructor: 3, Field: 4, Variable: 5, Class: 6, Interface: 7, Module: 8, Property: 9, Enum: 12, Keyword: 13, Snippet: 14, Struct: 21 },
  MarkdownString: class MarkdownString {
    constructor(value) {
      this.value = value;
    }
  },
  Hover: class Hover {
    constructor(contents, range) {
      this.contents = contents;
      this.range = range;
    }
  },
  CompletionItem: class CompletionItem {
    constructor(label, kind) {
      this.label = label;
      this.kind = kind;
      this.detail = undefined;
    }
  },
  SnippetString: class SnippetString {
    constructor(value) {
      this.value = value;
    }
  },
  ParameterInformation: class ParameterInformation {
    constructor(label) {
      this.label = label;
    }
  },
  SignatureInformation: class SignatureInformation {
    constructor(label, documentation, parameters) {
      this.label = label;
      this.documentation = documentation;
      this.parameters = parameters || [];
    }
  },
  SignatureHelp: class SignatureHelp {
    constructor() {
      this.signatures = [];
      this.activeSignature = 0;
      this.activeParameter = 0;
    }
  },
  SymbolKind: {
    Namespace: 3,
    Class: 5,
    Method: 6,
    Property: 7,
    Field: 8,
    Enum: 10,
    Interface: 11,
    Function: 12,
    Variable: 13,
    Struct: 23,
  },
  Position: class Position {
    constructor(line, character) {
      this.line = line;
      this.character = character;
    }
  },
  Range: class Range {
    constructor(startLine, startCharacter, endLine, endCharacter) {
      this.start = { line: startLine, character: startCharacter };
      this.end = { line: endLine, character: endCharacter };
    }
  },
  Diagnostic: class Diagnostic {
    constructor(range, message, severity) {
      this.range = range;
      this.message = message;
      this.severity = severity;
      this.source = undefined;
    }
  },
  DocumentSymbol: class DocumentSymbol {
    constructor(name, detail, kind, range, selectionRange) {
      this.name = name;
      this.detail = detail;
      this.kind = kind;
      this.range = range;
      this.selectionRange = selectionRange;
      this.children = [];
    }
  },
  Location: class Location {
    constructor(uri, range) {
      this.uri = uri;
      this.range = range;
    }
  },
  Uri: {
    parse: (text) => ({ text, toString: () => text }),
    file: (p) => ({ text: pathToFileURL(p).toString(), toString() { return this.text; }, fsPath: p }),
  },
  languages: {
    createDiagnosticCollection: (name) => {
      const store = new Map();
      collections.set(name, store);
      return {
        set: (uri, diagnostics) => store.set(uri.toString(), diagnostics),
        delete: (uri) => store.delete(uri.toString()),
        clear: () => store.clear(),
        dispose: () => store.clear(),
      };
    },
    registerDocumentSymbolProvider: (selector, provider) => registerProvider('documentSymbol', provider),
    registerDefinitionProvider: (selector, provider) => registerProvider('definition', provider),
    registerReferenceProvider: (selector, provider) => registerProvider('references', provider),
    registerHoverProvider: (selector, provider) => registerProvider('hover', provider),
    registerCompletionItemProvider: (selector, provider, ...triggerCharacters) => {
      provider.triggerCharacters = triggerCharacters;
      return registerProvider('completion', provider);
    },
    registerSignatureHelpProvider: (selector, provider) => registerProvider('signatureHelp', provider),
    registerDocumentSemanticTokensProvider: (selector, provider, legend) => registerProvider('semanticTokens', provider, legend),
    registerDocumentLinkProvider: (selector, provider) => registerProvider('documentLink', provider),
    registerInlayHintsProvider: (selector, provider) => registerProvider('inlayHints', provider),
  },
  commands: {
    registerCommand: (id, _handler) => ({ id, dispose: () => {} }),
    executeCommand: async (...args) => { executedCommands.push(args); },
  },
  window: {
    createOutputChannel: (name) => ({
      append: (text) => outputLines.push(text),
      appendLine: (line) => outputLines.push(line),
      dispose: () => {},
    }),
    showWarningMessage: (message) => warnings.push(message),
    // Status bar: tests read `statusItems` to assert the server phases.
    createStatusBarItem: (alignment, priority) => {
      const item = { text: '', name: '', tooltip: undefined, command: undefined, shown: false };
      statusItems.push(item);
      return {
        get text() { return item.text; },
        set text(v) { item.text = v; },
        get name() { return item.name; },
        set name(v) { item.name = v; },
        set tooltip(v) { item.tooltip = v; },
        get command() { return item.command; },
        set command(v) { item.command = v; },
        show: () => { item.shown = true; },
        hide: () => { item.shown = false; },
        dispose: () => {},
      };
    },
    activeTextEditor: null,
    onDidChangeActiveTextEditor: (listener) => subscribe('activeEditor', listener),
    registerCommand: (id, _handler) => ({ id, dispose: () => {} }),
  },
  workspace: {
    workspaceFolders: [{ uri: { fsPath: REPO_ROOT, toString: () => pathToFileURL(REPO_ROOT).toString() } }],
    textDocuments: [],
    // Defaults mirror package.json; `overrides` lets a test change a setting.
    getConfiguration: () => ({
      // `get(key, fallback)` — the real API returns the fallback when the
      // setting is unset, so the stub must honor it too.
      get: (key, fallback) => overrides[key] ?? defaults[key] ?? fallback,
    }),
    onDidOpenTextDocument: (listener) => subscribe('open', listener),
    onDidChangeTextDocument: (listener) =>
      subscribe('change', (event) => {
        // VS Code updates the buffer before change listeners run; model that
        // so `getText()` inside a listener sees the new content.
        if (event.document && event.document.applyEdits) {
          event.document.applyEdits(event.contentChanges || []);
        }
        listener(event);
      }),
    onDidCloseTextDocument: (listener) => subscribe('close', listener),
    onDidChangeConfiguration: (listener) => subscribe('config', listener),
  },
};

const defaults = {
  serverPath: 'tuzo-lsp',
  searchPaths: ['include', '.'],
  arc: true,
  inlayHints: true,
  "inlayHints.blockEnd": true,
  "inlayHints.designators": true,
  "inlayHints.postfixTypes": true,
  "inlayHints.memberTypes": true,
  "inlayHints.variableTypes": true,
  "inlayHints.inferredTypes": true,
  "inlayHints.parameterNames": 'all',
  arguments: [],
};
const overrides = {};

function subscribe(kind, listener) {
  if (!listeners.has(kind)) listeners.set(kind, []);
  listeners.get(kind).push(listener);
  return { dispose: () => {} };
}

function registerProvider(kind, provider, legend) {
  providers.set(kind, provider);
  if (legend) legends.set(kind, legend);
  return { dispose: () => {} };
}

function fire(kind, event) {
  for (const listener of listeners.get(kind) || []) listener(event);
}

// Intercept `require('vscode')` before extension.js is loaded.
const originalLoad = Module._load;
Module._load = function (request, ...rest) {
  if (request === 'vscode') return vscode;
  return originalLoad.call(this, request, ...rest);
};

const extension = require('../extension.js');

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

async function waitUntil(predicate, what, timeoutMs = 20000) {
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const value = predicate();
    if (value) return value;
    if (Date.now() > deadline) {
      throw new Error(`timed out waiting for ${what}`);
    }
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

function documentFor(file, text) {
  const state = { text };
  return {
    uri: { fsPath: file, toString: () => pathToFileURL(file).toString() },
    languageId: 'tuzo',
    getText: () => state.text,
    lineAt: (line) => ({ text: state.text.split(/\r?\n/)[line] }),
    offsetAt: (position) => positionToIndex(state.text, position),
    // Apply the editor's content changes to the buffer (in reverse, so the
    // earlier positions stay valid), as VS Code does before notifying.
    applyEdits(changes) {
      const edits = changes
        .map((change) => ({
          start: change.range ? positionToIndex(state.text, change.range.start) : 0,
          end: change.range ? positionToIndex(state.text, change.range.end) : state.text.length,
          text: change.text,
        }))
        .sort((a, b) => b.start - a.start);
      for (const edit of edits) {
        state.text = state.text.slice(0, edit.start) + edit.text + state.text.slice(edit.end);
      }
    },
  };
}

/** (0-based line, UTF-16 character) → index into the string (UTF-16 units). */
function positionToIndex(text, position) {
  const lines = text.split('\n');
  if (position.line >= lines.length) return text.length;
  let index = 0;
  for (let i = 0; i < position.line; i += 1) index += lines[i].length + 1;
  return index + Math.min(position.character, lines[position.line].length);
}

/** The (0-based line, UTF-16 character) an editor reports for `needle`, shifted
 *  `extra` characters into it. */
function positionOf(text, needle, extra = 0) {
  const index = text.indexOf(needle);
  if (index < 0) throw new Error(`needle not found: ${needle}`);
  const target = index + extra;
  const line = text.slice(0, target).split('\n').length - 1;
  const lineStart = text.lastIndexOf('\n', target - 1) + 1;
  // JS strings are UTF-16, so their length *is* the LSP character count.
  return new vscode.Position(line, target - lineStart);
}

// ---------------------------------------------------------------------------
// The scenario
// ---------------------------------------------------------------------------

async function main() {
  if (!fs.existsSync(SERVER)) {
    console.error(`FAIL: no server at ${SERVER} — run "cargo build -p tuzo-lsp" first (or set TUZO_LSP)`);
    process.exitCode = 1;
    return;
  }
  if (process.env.TUZO_LSP) overrides.serverPath = process.env.TUZO_LSP;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'tuzo-lsp-ext-'));
  const file = path.join(dir, 'probe.tuzo');
  const broken = 'int main(void) { return 0 }\n';
  const fixed = 'int main(void) { return 0; }\n';
  const uri = pathToFileURL(file).toString();
  fs.writeFileSync(file, broken);

  const context = { subscriptions: [] };
  try {
    await extension.activate(context);
    assert.deepStrictEqual(warnings, [], `unexpected warning: ${warnings.join('; ')}`);
    assert.ok(
      outputLines.some((line) => line.includes('tuzo-lsp started')),
      `expected a start log line, got: ${outputLines.join(' | ')}`,
    );
    assert.ok(
      outputLines.some((line) => line.includes(path.join('target', 'debug', 'tuzo-lsp'))),
      'a bare "tuzo-lsp" setting should prefer the workspace build output',
    );
    console.log('ok  activate → server started from the workspace build output');

    const collection = () => collections.get('tuzo');
    assert.ok(collection(), 'expected a "tuzo" diagnostic collection');

    // The client legend must carry every type the server can emit — a type
    // index past the legend makes VS Code silently drop the token (the
    // async/await `keyword` type shipped before this check existed and the
    // whole semantic layer went colorless).
    const legend = legends.get('semanticTokens');
    assert.ok(legend, 'expected the semantic tokens provider to register with a legend');
    for (const type of ['namespace', 'class', 'type', 'enum', 'function', 'variable', 'property', 'macro', 'enumMember', 'keyword']) {
      assert.ok(legend.tokenTypes.includes(type), `client legend must include "${type}"`);
    }
    assert.deepStrictEqual(legend.tokenModifiers, ['static', 'defaultLibrary', 'tuzoAsyncAnnotation']);
    console.log('ok  semantic tokens legend covers all server token types');

    // didOpen → diagnostics rendered into the collection (LSP → VS Code).
    fire('open', documentFor(file, broken));
    const diagnostics = await waitUntil(() => {
      const entries = collection().get(uri);
      return entries && entries.length ? entries : null;
    }, 'diagnostics for the opened buffer');
    assert.strictEqual(diagnostics.length, 1);
    assert.strictEqual(diagnostics[0].severity, vscode.DiagnosticSeverity.Error);
    assert.strictEqual(diagnostics[0].source, 'tuzo');
    assert.deepStrictEqual(diagnostics[0].range.start, { line: 0, character: 25 });
    assert.match(diagnostics[0].message, /Expected ';'/);
    console.log(`ok  didOpen → collection has ${diagnostics.length} diagnostic: ${diagnostics[0].message}`);

    // A valid edit must surface unused locals as VS Code warning diagnostics.
    const unused = 'int main(void) {\n    int new_value = 5;\n    return 0;\n}\n';
    fire('change', { document: documentFor(file, unused) });
    const unusedDiagnostics = await waitUntil(() => {
      const entries = collection().get(uri);
      return entries?.some((diagnostic) => diagnostic.message === "Unused variable 'new_value'")
        ? entries
        : null;
    }, 'the unused-local warning');
    const unusedDiagnostic = unusedDiagnostics.find((diagnostic) => diagnostic.message === "Unused variable 'new_value'");
    assert.strictEqual(unusedDiagnostic.severity, vscode.DiagnosticSeverity.Warning);
    // The caret sits on the name (`new_value` at column 8), matching clang's
    // unused-variable diagnostic (checker's `-Wall` family).
    assert.deepStrictEqual(unusedDiagnostic.range.start, { line: 1, character: 8 });
    console.log('ok  didChange → unused local rendered as a VS Code warning');

    // `[[deprecated]]` diagnostics must keep LSP tag 2: the editor only draws
    // its strikethrough when it receives DiagnosticTag.Deprecated, and the
    // hint severity keeps the dotted underline away.
    const deprecated = '[[deprecated]] typedef int OldWidth;\nint main(void) {\n    OldWidth width = 1;\n    return width;\n}\n';
    fire('change', { document: documentFor(file, deprecated) });
    const deprecatedDiagnostics = await waitUntil(() => {
      const entries = collection().get(uri);
      return entries?.some((diagnostic) => diagnostic.message === "'OldWidth' is deprecated")
        ? entries
        : null;
    }, 'the deprecated diagnostics');
    const struck = deprecatedDiagnostics.filter(
      (diagnostic) => Array.isArray(diagnostic.tags)
        && diagnostic.tags.includes(vscode.DiagnosticTag.Deprecated),
    );
    assert.strictEqual(struck.length, 2, JSON.stringify(deprecatedDiagnostics));
    assert.ok(
      struck.every((diagnostic) => diagnostic.severity === vscode.DiagnosticSeverity.Hint),
      'a deprecated occurrence must stay a hint, not a squiggly warning',
    );
    console.log('ok  deprecated diagnostics → Deprecated tag survives the conversion (strikethrough)');

    // didChange (full text) → cleared.
    fire('change', { document: documentFor(file, fixed) });
    await waitUntil(() => (collection().get(uri) || []).length === 0, 'cleared diagnostics');
    console.log('ok  didChange → collection cleared');

    const retriggerDocument = documentFor(path.join(dir, 'completion-retrigger.tuzo'), 'int main(void) { i }');
    const retriggerPosition = positionOf(retriggerDocument.getText(), 'i', 1);
    vscode.window.activeTextEditor = { document: retriggerDocument };
    executedCommands.length = 0;
    fire('change', {
      document: retriggerDocument,
      contentChanges: [{ range: { start: retriggerPosition, end: retriggerPosition }, rangeLength: 0, text: 'n' }],
    });
    assert.deepStrictEqual(executedCommands, [['editor.action.triggerSuggest', { auto: true }]]);
    executedCommands.length = 0;
    fire('change', {
      document: retriggerDocument,
      contentChanges: [{
        range: { start: retriggerPosition, end: { line: retriggerPosition.line, character: retriggerPosition.character + 1 } },
        rangeLength: 1,
        text: '',
      }],
    });
    assert.deepStrictEqual(executedCommands, [], 'deletion must not trigger suggestions');
    fire('change', {
      document: retriggerDocument,
      contentChanges: [{ range: { start: retriggerPosition, end: retriggerPosition }, rangeLength: 0, text: 'n' }],
    });
    assert.deepStrictEqual(executedCommands, [['editor.action.triggerSuggest', { auto: true }]], 'retyping must trigger suggestions again');
    vscode.window.activeTextEditor = null;

    // didClose → entry dropped from the collection.
    fire('close', documentFor(file, fixed));
    await waitUntil(() => !collection().has(uri), 'the closed document to be dropped');
    console.log('ok  didClose → entry dropped');

    // A non-tuzo document is ignored (no crash, no publish).
    fire('open', {
      uri: { fsPath: '/tmp/other.txt', toString: () => 'file:///tmp/other.txt' },
      languageId: 'plaintext',
      getText: () => 'hi',
    });
    await new Promise((resolve) => setTimeout(resolve, 100));
    assert.ok(!collection().has('file:///tmp/other.txt'), 'non-tuzo documents must not be sent');
    console.log('ok  non-tuzo document ignored');

    const moduleMap = path.join(path.dirname(file), 'module.tuzomodmap');
    const moduleFile = path.join(path.dirname(file), 'Demo.tuzo');
    const moduleUri = documentFor(moduleFile, '').uri.toString();
    const moduleSource = '@import DefinitelyMissingModule;\n';
    fs.writeFileSync(moduleMap, 'package Acme { module Demo { source "Demo.tuzo" } }');
    const moduleDocument = { ...documentFor(moduleFile, moduleSource), languageId: 'plaintext' };
    fire('open', moduleDocument);
    await waitUntil(() => collection().has(moduleUri), 'module diagnostics publication');
    assert.match(collection().get(moduleUri).map((diagnostic) => diagnostic.message).join('\n'),
      /Cannot find module 'DefinitelyMissingModule'/);
    const clientSource = '@import Acme.Demo;\n';
    const clientFile = path.join(path.dirname(file), 'DemoClient.tuzo');
    const clientDocument = { ...documentFor(clientFile, clientSource), languageId: 'plaintext' };
    fire('open', clientDocument);
    const moduleHover = await providers.get('hover').provideHover(
      clientDocument, positionOf(clientSource, 'Demo;'),
    );
    assert.match(moduleHover.contents.value, /\*\*module\*\* `Acme\.Demo`/);
    fire('close', clientDocument);
    fire('close', moduleDocument);
    console.log('ok  .tuzomodmap documents receive module hover and compiler diagnostics');

    // A syntax error and a type error on the *same* expression both reach VS
    // Code. The server reports both; the editor's hover shows one marker at a
    // time (the type error's range covers the missing `;`), but the collection -
    // what the Problems panel reads - carries the whole list.
    const nested = 'int main(void) {\n    [self release]\n    return 0;\n}\n';
    fire('open', documentFor(file, nested));
    const both = await waitUntil(() => {
      const entries = collection().get(uri);
      return entries && entries.length >= 2 ? entries : null;
    }, 'the syntax and the type diagnostic for one expression');
    const messages = both.map((diagnostic) => diagnostic.message);
    assert.ok(messages.some((m) => /Expected ';'/.test(m)), `syntax error dropped: ${JSON.stringify(messages)}`);
    assert.ok(messages.some((m) => /ARC mode/.test(m)), `type error dropped: ${JSON.stringify(messages)}`);
    console.log(`ok  nested diagnostics → collection has ${both.length}: syntax + type`);
    fire('close', documentFor(file, nested));

    // Outline and definition go through the registered providers, convert to VS
    // Code types, and answer from the server's index.
    const program = [
      '#import <Foundation/Foundation.htu>',
      '',
      '@interface Greeter : NPObject',
      '- (void)greet:(NPString)name from:(NPString)where;',
      '@end',
      '',
      '@implementation Greeter',
      '- (void)greet:(NPString)name from:(NPString)where {',
      '    [self greet:name from:name];',
      '}',
      '@end',
      '',
      'int main(void) {',
      '    NPString s = @"hi";',
      '    [s UTF8String];',
      '    return 0;',
      '}',
      '',
    ].join('\n');
    fire('open', documentFor(file, program));
    // Publishing is the same handler that stores the index, so waiting for the
    // publish means the outline/definition requests have something to answer.
    await waitUntil(() => collection().has(uri), 'the opened program to be published');
    await waitUntil(() => (collection().get(uri) || []).length === 0, 'a clean program');

    const symbolProvider = providers.get('documentSymbol');
    assert.ok(symbolProvider, 'expected a document symbol provider');
    const symbols = await symbolProvider.provideDocumentSymbols(documentFor(file, program));
    const names = symbols.map((symbol) => symbol.name);
    assert.deepStrictEqual(names, ['Greeter', 'Greeter', 'main'], JSON.stringify(symbols.map((s) => s.name)));
    assert.strictEqual(symbols[1].kind, vscode.SymbolKind.Class);
    assert.strictEqual(symbols[1].detail, '@implementation:tuzo_root');
    assert.strictEqual(symbols[1].children.length, 1);
    assert.strictEqual(symbols[1].children[0].name, 'greet:from:');
    assert.strictEqual(symbols[1].children[0].kind, vscode.SymbolKind.Method);
    console.log('ok  documentSymbol provider → outline with methods');

    const definitionProvider = providers.get('definition');
    assert.ok(definitionProvider, 'expected a definition provider');
    const programDocument = documentFor(file, program);
    const local = await definitionProvider.provideDefinition(programDocument, positionOf(program, 'greet:name from'));
    assert.strictEqual(local.length, 2, JSON.stringify(local));
    assert.strictEqual(local[0].uri.toString(), uri);
    assert.strictEqual(local[0].range.start.line, positionOf(program, '- (void)greet:(NPString)name from:(NPString)where;').line);

    const imported = await definitionProvider.provideDefinition(programDocument, positionOf(program, 'NPString s'));
    assert.strictEqual(imported.length, 1);
    assert.ok(
      imported[0].uri.toString().endsWith('include/Foundation/NPString.htu'),
      `expected a Foundation header, got ${imported[0].uri}`,
    );

    const missing = await definitionProvider.provideDefinition(programDocument, new vscode.Position(1, 0));
    assert.strictEqual(missing, undefined, 'a miss must stay a miss');
    console.log('ok  definition provider → local, imported header, and misses');

    const referencesProvider = providers.get('references');
    assert.ok(referencesProvider, 'expected a references provider');
    const references = await referencesProvider.provideReferences(
      programDocument,
      positionOf(program, '@interface Greeter', 11),
      { includeDeclaration: true },
    );
    const referenceLines = references
      .filter((location) => location.uri.toString() === uri)
      .map((location) => location.range.start.line);
    assert.deepStrictEqual(referenceLines, [
      positionOf(program, '@interface Greeter').line,
      positionOf(program, '@implementation Greeter').line,
    ]);
    console.log('ok  references provider → workspace results include class declaration and implementation');

    // Hover renders the server's markdown as a MarkdownString; a symbol the
    // server knows nothing about yields no hover at all.
    const hoverProvider = providers.get('hover');
    assert.ok(hoverProvider, 'expected a hover provider');
    const hover = await hoverProvider.provideHover(programDocument, positionOf(program, 'NPString s'));
    assert.ok(hover instanceof vscode.Hover);
    assert.ok(hover.contents.value.startsWith('**class** `NPString`'), hover.contents.value);
    assert.ok(hover.contents.value.includes('NPString.htu'), hover.contents.value);
    const noHover = await hoverProvider.provideHover(programDocument, new vscode.Position(1, 0));
    assert.strictEqual(noHover, undefined);
    console.log('ok  hover provider → markdown, and nothing for a non-symbol');

    // Completion carries the VS Code completion kind and the detail line.
    const completionProvider = providers.get('completion');
    assert.ok(completionProvider, 'expected a completion provider');
    assert.deepStrictEqual(completionProvider.triggerCharacters, [':', '(', ',', '-', '[', '@']);
    const prefixPosition = positionOf(program, 'NPString s');
    prefixPosition.character += 3; // `NPS` typed
    const completions = await completionProvider.provideCompletionItems(programDocument, prefixPosition);
    assert.ok(completions.length > 0, 'expected completion items');
    assert.ok(completions.every((item) => item.label.startsWith('NPS')), JSON.stringify(completions.map((c) => c.label)));
    const npstring = completions.find((item) => item.label === 'NPString');
    assert.ok(npstring, `expected NPString in ${completions.map((c) => c.label)}`);
    assert.strictEqual(npstring.kind, vscode.CompletionItemKind.Class);
    assert.strictEqual(npstring.detail, '@interface:NPObject');
    // The item carries the range it replaces: the typed name as the server sees
    // it. Handing that to the editor is what makes the popup show at all inside
    // a send (its own word rules swallow the `[`) and what stops an accepted
    // label from being appended to what was typed (`TestGeneric::TestGeneric::`).
    assert.ok(npstring.range, 'expected the completion item to carry a replacement range');
    assert.strictEqual(npstring.range.start.character, prefixPosition.character - 3);
    assert.strictEqual(npstring.range.end.character, prefixPosition.character);
    console.log(`ok  completion provider → ${completions.length} item(s), kinds and details converted`);

    for (const [typed, candidate] of [['i', 'int'], ['in', 'int'], ['c', 'char'], ['ch', 'char'], ['cha', 'char'], ['con', 'const'], ['stat', 'static'], ['constexpr', 'constexpr']]) {
      const source = `int main(void) { ${typed} }`;
      const keywordFile = path.join(dir, `completion-${typed}.tuzo`);
      const document = documentFor(keywordFile, source);
      fire('open', document);
      const items = await completionProvider.provideCompletionItems(
        document,
        positionOf(source, typed, typed.length),
      );
      const keyword = items.find((item) => item.label === candidate);
      assert.ok(keyword, `${typed}: ${items.map((item) => item.label).slice(-40)}`);
      assert.strictEqual(keyword.kind, vscode.CompletionItemKind.Keyword);
    }
    const directive = '#incl';
    const directiveFile = path.join(dir, 'completion-directive.tuzo');
    const directiveDocument = documentFor(directiveFile, directive);
    fire('open', directiveDocument);
    const directiveItems = await completionProvider.provideCompletionItems(
      directiveDocument,
      positionOf(directive, directive, directive.length),
    );
    const include = directiveItems.find((item) => item.label === '#include');
    assert.ok(include, `#incl: ${directiveItems.map((item) => item.label)}`);
    assert.strictEqual(include.range.start.character, 0);
    assert.strictEqual(include.range.end.character, directive.length);
    console.log('ok  completion provider → C/Tuzo keywords and preprocessor directives');

    for (const [typed, label, expected] of [
      ['if', 'if (expression) { statements }', 'if (${1:condition}) {\n    ${2:statements}\n}'],
      ['ifb', 'if (expression) { statements }', 'if (${1:condition}) {\n    ${2:statements}\n}'],
      ['@noarc', '@noarc { statement }', '@noarc {\n    ${1:manual_retain_release_code}\n}'],
      ['@try', '@try { statements } @catch (exception) { handler }', '@try {\n    ${1:statements}\n} @catch (${2:id error}) {\n    ${3:handle_error}\n}'],
      ['@namespace', '@namespace Name … @endns', '@namespace ${1:Name}\n    ${2:declarations}\n@endns'],
    ]) {
      const source = `int main(void) {\n    ${typed}\n}`;
      const document = documentFor(path.join(dir, `completion-snippet-${typed.replace('@', '')}.tuzo`), source);
      const items = await completionProvider.provideCompletionItems(document, positionOf(source, typed, typed.length));
      const snippet = items.find((item) => item.kind === vscode.CompletionItemKind.Snippet && item.label === label);
      assert.ok(snippet, `${typed}: ${items.map((item) => item.label)}`);
      assert.ok(snippet.insertText instanceof vscode.SnippetString);
      assert.strictEqual(snippet.insertText.value, expected);
      assert.strictEqual(snippet.range.inserting.start.character, positionOf(source, typed).character);
      assert.strictEqual(snippet.filterText, typed);
      assert.strictEqual(snippet.range.replacing.end.character, positionOf(source, typed, typed.length).character);
    }
    console.log('ok  completion provider → block snippets with previews, indentation, and tab stops');

    const attributeSource = '[[no]] int f(void);\nstruct [[gnu::pa]] S;';
    const attributeDocument = documentFor(path.join(dir, 'completion-attributes.tuzo'), attributeSource);
    fire('open', attributeDocument);
    for (const [needle, name] of [['[[no', 'nodiscard'], ['gnu::pa', 'packed']]) {
      const cursor = positionOf(attributeSource, needle, needle.length);
      const items = await completionProvider.provideCompletionItems(attributeDocument, cursor);
      const item = items.find((item) => item.label === name);
      assert.ok(item, `${needle}: ${items.map((item) => item.label)}`);
      assert.strictEqual(item.range.start.character, cursor.character - 2);
      assert.strictEqual(item.range.end.character, cursor.character);
    }
    console.log('ok  completion provider → attribute names without replacing brackets or scope');

    // Member completion: inside a send, the local's class answers, so `[s UTF8S`
    // offers only NPString's own member.
    const members = await completionProvider.provideCompletionItems(
      programDocument,
      positionOf(program, '[s UTF8S', 8),
    );
    assert.deepStrictEqual(members.map((item) => item.label), ['UTF8String']);
    assert.strictEqual(members[0].kind, vscode.CompletionItemKind.Method);
    console.log('ok  completion provider → receiver members inside a send');

    const typingFile = path.join(dir, 'completion-typing.tuzo');
    const typingSource = 'int calculateTotal(void) { return 1; }\nint main(void) { return 0; }';
    const typingUri = documentFor(typingFile, typingSource).uri.toString();
    fire('open', documentFor(typingFile, typingSource));
    await waitUntil(() => collection().has(typingUri), 'completion document to be indexed');
    const partialSource = typingSource.replace('return 0;', 'calcu');
    const partialDocument = documentFor(typingFile, partialSource);
    fire('change', { document: partialDocument });
    const calcu = positionOf(partialSource, ' calcu }', 6);
    const functions = await completionProvider.provideCompletionItems(partialDocument, calcu);
    const calculate = functions.find((item) => item.label === 'calculateTotal');
    assert.ok(calculate, `calcu: ${functions.map((item) => item.label)}`);
    assert.strictEqual(calculate.kind, vscode.CompletionItemKind.Function);
    assert.deepStrictEqual(calculate.range.start, { line: calcu.line, character: calcu.character - 5 });
    assert.deepStrictEqual(calculate.range.end, { line: calcu.line, character: calcu.character });
    console.log('ok  completion provider → function prefix in an incomplete statement');

    // Signature help: the parameter the cursor is filling in comes from the
    // server's argument ranges, and the label is shown as-is.
    const signatureProvider = providers.get('signatureHelp');
    assert.ok(signatureProvider, 'expected a signature help provider');
    const help = await signatureProvider.provideSignatureHelp(
      programDocument,
      positionOf(program, '[self greet:name from:name', 22),
    );
    assert.ok(help instanceof vscode.SignatureHelp, 'expected a SignatureHelp');
    assert.strictEqual(help.activeParameter, 1);
    assert.strictEqual(help.signatures.length, 1);
    assert.strictEqual(help.signatures[0].label, '- (void)greet:(NPString)name from:(NPString)where');
    assert.deepStrictEqual(help.signatures[0].parameters.map((p) => p.label), [
      '(NPString)name',
      '(NPString)where',
    ]);
    const noHelp = await signatureProvider.provideSignatureHelp(programDocument, new vscode.Position(1, 0));
    assert.strictEqual(noHelp, undefined, 'outside a call there is no signature');
    console.log('ok  signatureHelp provider → label, parameters, active parameter');

    // Full sync: the change event still carries the editor's ranges (the mock
    // applies them to the buffer first, as VS Code does), but the extension
    // forwards the whole buffer. Delete the `;` of `return 0;`, then put it back.
    const semicolon = positionOf(program, 'return 0;', 8);
    fire('change', {
      document: programDocument,
      contentChanges: [{ range: { start: semicolon, end: { line: semicolon.line, character: semicolon.character + 1 } }, text: '' }],
    });
    const introduced = await waitUntil(() => {
      const entries = collection().get(uri);
      return entries && entries.length ? entries : null;
    }, 'the range edit to be diagnosed');
    assert.match(introduced[0].message, /Expected ';'/);
    assert.strictEqual(introduced[0].range.start.line, semicolon.line);

    fire('change', {
      document: programDocument,
      contentChanges: [{ range: { start: semicolon, end: semicolon }, text: ';' }],
    });
    await waitUntil(() => (collection().get(uri) || []).length === 0, 'the range edit to be undone');
    console.log('ok  didChange (full sync) → diagnostics track the edit');

    // The provider must answer from the real server with the compiler's own
    // types — class names and locals included. An empty answer here is the
    // "everything falls back to the grammar" bug: variables go white and no
    // theme can help, because no semantic token ever arrives.
    const tokenFile = path.join(dir, 'tokens.tuzo');
    const tokenText = [
      '@interface Token : NPObject',
      '@end',
      'int main(void) {',
      '    Token t = 0;',
      '    return 0;',
      '}',
      '',
    ].join('\n');
    const tokenUri = pathToFileURL(tokenFile).toString();
    fire('open', documentFor(tokenFile, tokenText));
    await waitUntil(
      () => collections.get('tuzo').get(tokenUri) !== undefined,
      'the token probe document to publish once',
    );
    const tokenProvider = providers.get('semanticTokens');
    let probeData = [];
    for (let attempt = 0; attempt < 200 && probeData.length === 0; attempt += 1) {
      const answer = await tokenProvider.provideDocumentSemanticTokens(documentFor(tokenFile, tokenText));
      probeData = Array.from(answer?.data ?? []);
      if (probeData.length === 0) await new Promise((resolve) => setTimeout(resolve, 25));
    }
    assert.ok(probeData.length > 0, 'semantic token provider returned no tokens from the real server');
    const decodedTokens = [];
    let tokenLine = 0;
    let tokenChar = 0;
    for (let i = 0; i + 4 < probeData.length; i += 5) {
      if (probeData[i] > 0) {
        tokenLine += probeData[i];
        tokenChar = probeData[i + 1];
      } else {
        tokenChar += probeData[i + 1];
      }
      decodedTokens.push([tokenLine, tokenChar, probeData[i + 3]]);
    }
    const tokenAt = new Map(decodedTokens.map(([l, c, t]) => [`${l}:${c}`, t]));
    assert.strictEqual(
      tokenAt.get('3:4'), 1,
      `class-name use must be class: ${JSON.stringify(decodedTokens)}`,
    );
    assert.strictEqual(
      tokenAt.get('3:10'), 5,
      `local variable must be variable: ${JSON.stringify(decodedTokens)}`,
    );
    console.log('ok  semantic tokens flow end-to-end (class + variable from the real server)');

    // The inlay provider must bridge the server's hints to VS Code: without the
    // registration VS Code never asks, which is the "no gray hints at all"
    // failure mode. A free call with a known signature yields one hint per
    // named parameter, at the argument's own position.
    const inlayFile = path.join(dir, 'inlays.tuzo');
    const inlayText = [
      'int add(int a, int b) { return a + b; }',
      'int main(void) { return add(1, 2); }',
      '@namespace FsEngine',
      '    @namespace Detail',
      '        @interface FsBox<T> : tuzo_root',
      '        @end',
      '    @endns',
      '@endns',
      '',
    ].join('\n');
    const inlayUri = pathToFileURL(inlayFile).toString();
    fire('open', documentFor(inlayFile, inlayText));
    await waitUntil(
      () => collections.get('tuzo').get(inlayUri) !== undefined,
      'the inlay probe document to publish once',
    );
    const inlayProvider = providers.get('inlayHints');
    assert.ok(inlayProvider, 'inlay hints provider not registered');
    const inlayDocument = documentFor(inlayFile, inlayText);
    const inlayRange = { start: { line: 0, character: 0 }, end: { line: 8, character: 0 } };
    let inlayHints = [];
    for (let attempt = 0; attempt < 200 && inlayHints.length === 0; attempt += 1) {
      const answer = await inlayProvider.provideInlayHints(inlayDocument, inlayRange);
      inlayHints = answer || [];
      if (inlayHints.length === 0) await new Promise((resolve) => setTimeout(resolve, 25));
    }
    // The provider bridges both kinds: LSP Parameter (1) → VS Code Parameter
    // (2), LSP Type (2) → VS Code Type (1). A free call yields one hint per
    // named parameter, and the signature/use sites yield type hints.
    const parameterHints = inlayHints.filter((h) => h.kind === 2);
    assert.strictEqual(
      parameterHints.length,
      2,
      `expected two parameter inlays: ${JSON.stringify(inlayHints)}`,
    );
    assert.strictEqual(parameterHints[0].label, 'a:');
    assert.strictEqual(parameterHints[1].label, 'b:');
    const typeHints = inlayHints.filter((h) => h.kind === 1);
    assert.ok(
      typeHints.some((h) => h.label === ' -> int'),
      `expected a return-type hint: ${JSON.stringify(inlayHints)}`,
    );
    const blockEndHints = inlayHints.filter((h) => h.kind === undefined);
    assert.deepStrictEqual(
      blockEndHints.map((h) => [h.label, h.position.line, h.position.character, h.paddingLeft]),
      [['FsBox<T>', 5, 12, true], ['Detail', 6, 10, true], ['FsEngine', 7, 6, true]],
    );
    overrides.inlayHints = false;
    assert.deepStrictEqual(await inlayProvider.provideInlayHints(inlayDocument, inlayRange), []);
    overrides.inlayHints = true;
    console.log('ok  inlay hints flow end-to-end (parameters, types, and block names)');

    // Build switches reach the server: `tuzo.arc: false` must spawn with
    // `-fno-tuzo-arc`, which is what makes an MRC project stop showing ARC
    // errors (the analysis then matches the build).
    overrides.arc = false;
    overrides.arguments = ['-fno-checker'];
    outputLines.length = 0;
    fire('config', { affectsConfiguration: (section) => section === 'tuzo' });
    await waitUntil(
      () => outputLines.some((line) => line.includes('tuzo-lsp started')),
      'the restarted server with the project flags',
    );
    const started = outputLines.find((line) => line.includes('tuzo-lsp started'));
    assert.ok(started.includes('-fno-tuzo-arc'), started);
    assert.ok(started.includes('-fno-checker'), started);
    console.log('ok  tuzo.arc / tuzo.arguments → passed to the server');
    overrides.arc = true;
    overrides.arguments = [];

    // A missing server must not throw: it warns, stays inert, and a settings
    // change brings it back without reloading the window.
    await extension.deactivate();
    // A fresh extension host: no listeners left over from the first activate.
    listeners.clear();
    warnings.length = 0;
    overrides.serverPath = path.join(dir, 'no-such-server');
    await extension.activate({ subscriptions: [] });
    assert.ok(
      warnings.some((warning) => warning.includes('failed to start')),
      `expected a "failed to start" warning, got: ${warnings.join(' | ')}`,
    );
    console.log('ok  missing server → warning, no crash');

    outputLines.length = 0;
    overrides.serverPath = SERVER;
    fire('config', { affectsConfiguration: (section) => section === 'tuzo' });
    await waitUntil(() => outputLines.some((line) => line.includes('tuzo-lsp started')), 'the restarted server');
    fire('open', documentFor(file, broken));
    const revived = await waitUntil(() => {
      const entries = collection().get(uri);
      return entries && entries.length ? entries : null;
    }, 'diagnostics after the restart');
    assert.match(revived[0].message, /Expected ';'/);
    console.log('ok  settings change → server revived and reporting again');
  } catch (error) {
    process.exitCode = 1;
    console.error(`FAIL: ${error.stack || error.message}`);
    if (outputLines.length) console.error(`extension log:\n${outputLines.join('\n')}`);
  } finally {
    await extension.deactivate();
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

let exited = false;
process.on('exit', () => {
  exited = true;
});
main().then(() => {
  if (!exited && process.exitCode !== 1) console.log('\nextension.test.js: all checks passed');
  if (!exited) process.exit(process.exitCode || 0); // the server's stdio keeps the loop alive
});
