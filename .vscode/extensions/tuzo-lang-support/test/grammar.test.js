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

const numbers = compiled('numbers');
const character = compiled('character');
const attributeBegin = new RegExp(rules('c23-attributes')[0].begin);
const messageRules = rules('c-function-call');
const messageType = new RegExp(messageRules[0].match);
const genericType = new RegExp(messageRules[1].match);
const unarySelector = new RegExp(messageRules[2].match);
const keywordSelector = new RegExp(messageRules[3].match);

assert.strictEqual(messageType.test('[NPError alloc]'), true);
assert.strictEqual(messageType.test('[Box<NPString *> alloc]'), true);
assert.strictEqual(genericType.test('<NPString *>'), true);
assert.strictEqual(unarySelector.test(' alloc]'), true);
assert.strictEqual(unarySelector.test(' score]'), true);
assert.strictEqual(keywordSelector.test(' initWithItem:'), true);
assert.strictEqual(unarySelector.test(' item]'), true);
assert.strictEqual(attributeBegin.test('[[deprecated]]'), true);
assert.strictEqual(attributeBegin.test('[[gnu::packed]]'), true);
assert.strictEqual(attributeBegin.test('[[Counter alloc] initWithValue:9]'), false);
assert.strictEqual(attributeBegin.test('[[Box<NPString *> alloc] initWithItem:@"mixed"]'), false);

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