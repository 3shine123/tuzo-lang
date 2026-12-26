'use strict';

/**
 * Checks the TextMate grammar's numeric/character token boundaries without
 * VS Code.
 *
 * The bug this guards: C23 digit separators (`1'000'000`) are one numeric
 * token, but the old grammar lexed the integer `1`, then let the apostrophe
 * open a `string.quoted.single` region that swallowed the rest of the file.
 * The number rules now consume separators, and the character rule refuses to
 * start after an identifier/number character.
 *
 *   node .vscode/extensions/tuzo-lang-support/test/grammar.test.js
 */

const assert = require('assert');
const fs = require('fs');
const path = require('path');

const grammarPath = path.join(__dirname, '..', 'syntaxes', 'tuzo.tmLanguage.json');
const grammar = JSON.parse(fs.readFileSync(grammarPath, 'utf8'));

// Run independently of the regex checks with VS Code's bundled engine:
// ELECTRON_RUN_AS_NODE=1 <VS Code executable> grammar.test.js --textmate <node_modules.asar>
if (process.argv[2] === '--textmate') {
  checkTextMate(process.argv[3]).catch((error) => {
    console.error(error);
    process.exitCode = 1;
  });
  return;
}

async function checkTextMate(modules) {
  const tm = require(path.join(modules, 'vscode-textmate'));
  const onig = require(path.join(modules, 'vscode-oniguruma'));
  const wasm = fs.readFileSync(path.join(modules, 'vscode-oniguruma', 'release', 'onig.wasm'));
  await onig.loadWASM(wasm.buffer.slice(wasm.byteOffset, wasm.byteOffset + wasm.byteLength));
  const registry = new tm.Registry({ onigLib: Promise.resolve(onig), loadGrammar: async () => grammar });
  const tokenizer = await registry.loadGrammar(grammar.scopeName);
  function check(source, cases) {
    let stack = tm.INITIAL;
    const lines = source.split(/\r?\n/);
    const tokens = lines.map((line) => {
      const result = tokenizer.tokenizeLine(line, stack);
      stack = result.ruleStack;
      return result.tokens;
    });
    for (const [line, start, word, scope, excluded] of cases) {
      assert.strictEqual(lines[line - 1].slice(start, start + word.length), word);
      const token = tokens[line - 1].find((t) => t.startIndex <= start && t.endIndex > start);
      const label = `${line}:${start} ${word}: ${token?.scopes.join(' ')}`;
      assert(token, label);
      if (scope) {
        assert.deepStrictEqual([token.startIndex, token.endIndex], [start, start + word.length], label);
        assert.strictEqual(token.scopes.at(-1), scope, label);
      }
      if (excluded) assert(!token.scopes.includes(excluded), label);
    }
  }
  check([
    '@interface WeakHolder : NPObject {',
    '    @public',
    '    __weak id _target;',
    '}',
    '@end',
  ].join('\\n'), [
    [3, 4, '__weak', 'storage.modifier.ownership.weak.tuzo'],
  ]);
  const asyncScope = 'keyword.control.async.annotation.tuzo';
  const weakScope = 'storage.modifier.ownership.weak.tuzo';
  const awaitWhenScope = 'keyword.control.async';
  check('__weak id target;\\n@interface Watcher { @public __weak id _target; }', [
    [1, 0, '__weak', weakScope],
    [2, 29, '__weak', weakScope],
  ]);
  check([
    'async int work(void) throws;',
    'use(async ^{ return 1; });',
    'await task;',
    'when (ready) {}',
  ].join('\n'), [
    [1, 0, 'async', asyncScope], [1, 21, 'throws', asyncScope],
    [2, 4, 'async', asyncScope],
    [3, 0, 'await', awaitWhenScope], [4, 0, 'when', awaitWhenScope],
  ]);
  const typedTailFixture = path.resolve(__dirname, '../../../../tests/golden/68_typed_variadic/method_tail.tuzo');
  check(fs.readFileSync(typedTailFixture, 'utf8'), [
    [5, 20, 'values', 'variable.parameter.function.objc'],
    [6, 40, 'values', 'variable.parameter.function.objc'],
    [11, 20, 'values', 'variable.parameter.function.objc'],
    [19, 40, 'values', 'variable.parameter.function.objc'],
  ]);
  const methodScope = 'meta.function.objc';
  const fixture = path.resolve(__dirname, '../../../../tests/golden/48_async_throws_await/async_throws_await.tuzo');
  check(fs.readFileSync(fixture, 'utf8'), [
    [16, 2, 'async', asyncScope], [16, 27, 'throws', asyncScope],
    [17, 2, 'async', asyncScope], [17, 28, 'throws', asyncScope],
    [26, 2, 'async', asyncScope], [26, 27, 'throws', asyncScope],
    [26, 34, 'NetErr', 'meta.exception-type.tuzo', 'meta.return-type.objc'],
    [27, 4, 'if', 'keyword.control', methodScope],
    [27, 19, '@throw', 'storage.type.objc', methodScope],
    [31, 4, 'return', 'keyword.control.return', methodScope],
    [34, 2, 'async', asyncScope], [34, 28, 'throws', asyncScope],
    [35, 4, 'if', 'keyword.control', methodScope],
    [36, 4, 'return', 'keyword.control.return', methodScope],
    [39, 2, 'async', asyncScope],
  ]);
  check([
    '@interface Api',
    '+ final async (int)load:(int)x throws(NetErr *);',
    '- (async)throws:(int)throws;',
    '- (int)tail:(int)x async throws;',
    '@end',
    '@implementation Api',
    '- (int)load:(int)x throws(NetErr *) { entry:{',
    '    if (x) @throw e;',
    '    return x;',
    '} }',
    '- async (int)probe:(int)x throws { entry:{',
    '    return throws(x);',
    '} }',
    '- async (int)next { return 0; }',
    '@end',
  ].join('\n'), [
    [2, 8, 'async', asyncScope], [2, 31, 'throws', asyncScope],
    [3, 3, 'async', null, asyncScope],
    [3, 9, 'throws', 'entity.name.function.objc', asyncScope],
    [3, 21, 'throws', 'variable.parameter.function.objc', asyncScope],
    [4, 19, 'async', null, asyncScope], [4, 25, 'throws', asyncScope],
    [7, 19, 'throws', asyncScope], [7, 38, 'entry', null, methodScope],
    [8, 4, 'if', 'keyword.control', methodScope],
    [8, 11, '@throw', 'storage.type.objc', methodScope],
    [9, 4, 'return', 'keyword.control.return', methodScope],
    [11, 2, 'async', asyncScope], [11, 26, 'throws', asyncScope],
    [11, 35, 'entry', null, methodScope],
    [12, 4, 'return', 'keyword.control.return', methodScope],
    [12, 11, 'throws', 'entity.name.function.objc', asyncScope],
    [14, 2, 'async', asyncScope],
  ]);
  check([
    '@package Acme.Runtime;',
    '@module Components;',
    '@interface Widget : tuzo_root {',
    '@internal',
    '    int hidden;',
    '}',
    '@package',
    '- (int)shared;',
    '@internal',
    '+ (int)local;',
    '@end',
  ].join('\n'), [
    [1, 0, '@package', 'storage.type.objc'],
    [1, 9, 'Acme', 'entity.name.type.namespace'],
    [1, 13, '.', 'punctuation.separator.namespace'],
    [1, 14, 'Runtime', 'entity.name.type.namespace'],
    [2, 8, 'Components', 'entity.name.type.namespace'],
    [4, 0, '@internal', 'storage.type.objc'],
    [7, 0, '@package', 'storage.type.objc', 'meta.module.tuzo'],
    [8, 7, 'shared', 'entity.name.function.objc'],
    [9, 0, '@internal', 'storage.type.objc'],
    [10, 7, 'local', 'entity.name.function.objc'],
  ]);
  registry.dispose();
  console.log('TextMate method scopes: ALL OK');
}

function rules(name) {
  const block = grammar.repository[name];
  assert(block, `missing repository rule #${name}`);
  return block.patterns || [];
}

function compiled(name) {
  return rules(name).map((rule) => {
    assert(rule.match, `#${name} rule without a match: ${JSON.stringify(rule)}`);
    return new RegExp(rule.match);
  });
}

// Every regex must at least compile under the editor's engine shape.
for (const name of ['comments', 'strings', 'character', 'numbers']) {
  for (const rule of rules(name)) {
    for (const key of ['match', 'begin', 'end']) {
      if (rule[key]) new RegExp(rule[key]);
    }
  }
}

// Format placeholders inside string literals: standard printf conversions plus
// the Tuzo/ObjC `%?` and `%@`. A bare `?` in prose must stay plain text.
const placeholders = rules('strings')
  .flatMap((rule) =>
    (rule.patterns || []).filter((p) => p.name === 'constant.other.placeholder.objc'),
  )
  .map((rule) => new RegExp(rule.match));
assert.strictEqual(placeholders.length, 2, 'both string rules need a placeholder pattern');

function placeholderToken(text) {
  for (const re of placeholders) {
    const m = re.exec(text);
    if (m) return m[0];
  }
  return null;
}

for (const token of [
  '%?',
  '%@',
  '%d',
  '%b',
  '%B',
  '%#012llb',
  '%5?',
  '%-8?',
  '%.3?',
  '%*?',
  '%.*?',
  '%1$d',
  '%lld',
  "%- +'#08.2Lf",
  '%%',
]) {
  assert.strictEqual(placeholderToken(token), token, `${token} is not a format placeholder`);
}
for (const text of ['?', 'ready?', 'what?']) {
  assert.strictEqual(placeholderToken(text), null, `${text} must stay plain string text`);
}
assert.strictEqual(placeholderToken('%%?'), '%%', 'only the escaped percent is a placeholder');

const [tryRule] = rules('objc-at-exception');
for (const [repository, keyword] of [
  ['tuzo-at-defer', '@defer'],
  ['tuzo-noarc', '@noarc'],
  ['objc-at-autoreleasepool', '@autoreleasepool'],
]) {
  const [rule] = rules(repository);
  assert.strictEqual(new RegExp(rule.match).exec(`${keyword} {`)[0], keyword);
  assert.strictEqual(rule.name, tryRule.name, `${keyword} should share the @try scope`);
}

for (const patterns of [grammar.patterns, rules('objc-at-implementation')[0].patterns]) {
  assert(patterns.some((rule) => rule.include === '#objc-at-autoreleasepool'));
}

const conditional = rules('preprocessor').find((rule) => rule.name === 'keyword.control.directive');
for (const context of ['objc-at-interface', 'objc-at-implementation']) {
  const [rule] = rules(context);
  assert(rule.patterns.some((p) => p.include === '#preprocessor'), `${context} must highlight preprocessor directives`);
  const directive = context.replace('objc-at-', '@');
  const begin = new RegExp(rule.begin);
  const value = begin.exec(`${directive} struct Logs::EventRing`);
  assert.deepStrictEqual(value.slice(1, 4), [directive, 'struct', 'Logs::EventRing']);
  assert.strictEqual(rule.beginCaptures[2].name, 'storage.type.struct.objc');
  assert.strictEqual(rule.beginCaptures[3].name, 'entity.name.type');
  const object = begin.exec(`${directive} Counter : NPObject`);
  assert.strictEqual(object[2], undefined);
  assert.strictEqual(object[3], 'Counter');
  assert.strictEqual(object[5], 'NPObject');
  assert.strictEqual(rule.beginCaptures[5].name, 'entity.other.inherited-class');
}
for (const directive of ['#ifdef KERNEL_LEGACY', '  #ifndef KERNEL_LEGACY', '#else', '#endif']) {
  assert(new RegExp(conditional.match).test(directive), `${directive} must use the directive scope`);
}

const [moduleImport, moduleMapKeywords] = rules('module-directives');
const importBegin = new RegExp(moduleImport.begin);
const importEnd = new RegExp(moduleImport.end);
const importName = moduleImport.patterns.find((rule) => rule.name === 'entity.name.type.namespace');
const importDot = moduleImport.patterns.find((rule) => rule.name === 'punctuation.separator.namespace');
const importTail = '@import GameEngine.Gameplay; int unrelated;'.split(importBegin).at(-1);
const importNameText = importTail.split(importEnd)[0];
assert.deepStrictEqual(importNameText.match(new RegExp(importName.match, 'g')), ['GameEngine', 'Gameplay']);
assert.deepStrictEqual(importNameText.match(new RegExp(importDot.match, 'g')), ['.']);
assert(!importBegin.test('@namespace GameEngine'));
assert(!importBegin.test('@module GameEngine'));
assert(!importBegin.test('@package GameEngine'));
assert(!importBegin.test('@export GameEngine'));
const moduleMapKeyword = new RegExp(moduleMapKeywords.match);
for (const keyword of ['package', 'module', 'header', 'private', 'textual', 'umbrella', 'exclude', 'source', 'use', 'export']) {
  assert.strictEqual(moduleMapKeyword.exec(`${keyword} Name`)[0], keyword);
}
assert.strictEqual(moduleMapKeywords.name, 'keyword.other.module-map.tuzo');
const ownershipAttribute = new RegExp(rules('ownership-attributes')[0].begin);
const forInPattern = rules('for-in')[0];
const forInBegin = new RegExp(forInPattern.begin);
const rangeOperator = new RegExp(forInPattern.patterns.find((rule) => rule.name === 'keyword.operator.range.tuzo').match);
const embedPattern = rules('preprocessor').find((rule) => rule.name === 'meta.preprocessor.embed.tuzo');
assert(forInBegin.test('for (auto row in rows)'));
assert(forInBegin.test('for (NPString row in rows)'));
assert(forInBegin.test('for (auto row in 0..<count)'));
assert.strictEqual(rangeOperator.exec('..<')?.[0], '..<');
assert.strictEqual(rangeOperator.exec('...')?.[0], '...');
assert(new RegExp(embedPattern.begin).test('#embed "resource.bin" limit(4) prefix(1,)'));
assert(ownershipAttribute.test('__attribute__((np_returns_retained))'));
assert(ownershipAttribute.test('__attribute((np_returns_not_retained))'));
assert(!ownershipAttribute.test('__attribute__((aligned(16)))'));

const methodSignature = rules('method-signature')[0];
const namedTail = /\b([A-Za-z_][A-Za-z0-9_]*)\s*(?=\.\.\.)/;
for (const declaration of [
  'int sum(int values...)',
  '- (int)sum:(int)values...',
]) {
  assert.strictEqual(namedTail.exec(declaration)?.[1], 'values', declaration);
}
assert.strictEqual(namedTail.test('(int)values'), false);
const methodBegin = new RegExp(methodSignature.begin);
for (const sign of ['-', '+']) {
  assert.deepStrictEqual(methodBegin.exec(`${sign} final async (int)value;`).slice(1), ['final', 'async']);
  assert.deepStrictEqual(methodBegin.exec(`${sign} async (int)value;`).slice(1), [undefined, 'async']);
  assert.deepStrictEqual(methodBegin.exec(`${sign} (async)value;`).slice(1), [undefined, undefined]);
  assert.deepStrictEqual(methodBegin.exec(`${sign} (int)value async throws;`).slice(1), [undefined, undefined]);
}
const asyncRules = rules('tuzo-soft-keywords').map((rule) => new RegExp(rule.match));
for (const line of ['async int work(void);', 'static async Result work(void);', 'use(async ^{ return 1; });']) {
  assert(asyncRules.some((rule) => rule.exec(line)?.[0].trim().endsWith('async')), line);
}
for (const line of ['int work(void) async;', 'int work(void) async throws;', '  async throws {', '- (int)work const async;', 'int async = 1;']) {
  assert(!asyncRules.some((rule) => rule.exec(line)?.[0].trim().endsWith('async')), line);
}
const returnType = methodSignature.patterns.find((rule) => rule.name === 'meta.return-type.objc');
assert(!returnType.patterns.some((rule) =>
  rule.name === 'storage.modifier.tuzo' || rule.include === '#tuzo-soft-keywords'));
const receiverConst = methodSignature.patterns.find(
  (rule) => rule.name === 'storage.modifier.tuzo' && new RegExp(rule.match).test('const'),
);
assert(receiverConst, 'receiver const must use the Tuzo modifier scope');
const receiverConstPattern = new RegExp(receiverConst.match);
for (const signature of [
  '- (unsigned)size const {',
  '- (bool)tryPeek:(int *)out const {',
  '- (unsigned)size const;',
  'const throws {',
]) {
  assert.strictEqual(receiverConstPattern.exec(signature)?.[0], 'const');
}
assert.strictEqual(receiverConstPattern.test('const:'), false);
assert.strictEqual(receiverConstPattern.test('constant'), false);
const argumentType = methodSignature.patterns.find(
  (rule) => rule.name === 'meta.argument-type.objc',
);
const argumentEnd = new RegExp(argumentType.end);
assert.strictEqual(argumentEnd.exec(')out const {')[2], 'out');
for (const qualifier of ['const', 'when', 'throws(int)']) {
  assert.strictEqual(argumentEnd.exec(`) ${qualifier} {`)[2], undefined);
}
assert.strictEqual(argumentEnd.exec(')throws {')[2], 'throws');

const numbers = compiled('numbers');
const character = compiled('character');
const attributeBegin = new RegExp(rules('c23-attributes')[0].begin);
const messageRules = rules('c-function-call');
const messageType = new RegExp(messageRules[0].match);
const genericType = new RegExp(messageRules[1].match);
const unarySelector = new RegExp(messageRules[2].match);
const keywordSelector = new RegExp(messageRules[3].match);

assert.strictEqual(messageType.test('[NPError alloc]'), true);
assert.strictEqual(messageType.test('[Box<NPString> alloc]'), true);
assert.strictEqual(genericType.test('<NPString *>'), true);
assert.strictEqual(unarySelector.test(' alloc]'), true);
assert.strictEqual(unarySelector.test(' score]'), true);
assert.strictEqual(keywordSelector.test(' initWithItem:'), true);
assert.strictEqual(unarySelector.test(' item]'), true);
assert.strictEqual(attributeBegin.test('[[deprecated]]'), true);
assert.strictEqual(attributeBegin.test('[[gnu::packed]]'), true);
assert.strictEqual(attributeBegin.test('[[Counter alloc] initWithValue:9]'), false);
assert.strictEqual(attributeBegin.test('[[Box<NPString> alloc] initWithItem:@"mixed"]'), false);

/** First number rule that matches `text` from its beginning, longest span. */
function numberToken(text) {
  let best = null;
  for (const re of numbers) {
    const anchored = new RegExp(`^(?:${re.source})`);
    const m = anchored.exec(text);
    if (m && (!best || m[0].length > best.length)) best = m[0];
  }
  return best;
}

function assertNumber(text) {
  assert.strictEqual(numberToken(text), text, `${text} is not one numeric token`);
}

for (const token of [
  "1'000'000",
  "0b1010'0101",
  "0x1'FF",
  "1'234.5",
  "0x1.8p3",
  "1e6",
  "10ULL",
  "3.14f",
]) {
  assertNumber(token);
}

// The apostrophe must not open a char literal inside a number.
assert.strictEqual(numberToken("1'000'000;"), "1'000'000");
assert.strictEqual(
  character.some((re) => re.test("1'000'000;")),
  false,
  "a digit separator must not start a character literal",
);

function charToken(text) {
  for (const re of character) {
    const m = re.exec(text);
    if (m) return m[0];
  }
  return null;
}

for (const token of ["'a'", "'\\n'", "'\\''", "u8'q'", "L'x'"]) {
  assert.strictEqual(charToken(token), token, `${token} is not one character literal`);
}

// A char literal still starts after an operator or parenthesis.
assert.strictEqual(charToken("('a')"), "'a'");

console.log('grammar: ALL OK');