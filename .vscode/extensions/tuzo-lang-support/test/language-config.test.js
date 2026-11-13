'use strict';

/**
 * Checks `language-configuration.json`'s indentation rules without VS Code.
 *
 * The interesting part is not "does the regex match" but what the editor ends up
 * producing, so this replays the algorithm VS Code actually runs (see
 * `src/vs/editor/common/languages/autoIndent.ts`):
 *
 *   - Enter inherits the leading whitespace of the nearest preceding line that
 *     is neither blank nor decrease-matching, plus one unit when that line
 *     matches `increaseIndentPattern`.
 *   - Typing a character that makes the current line match
 *     `decreaseIndentPattern` re-indents that line, walking further up past
 *     increase-matching ancestors to find the parent level.
 *
 * Tuzo/ObjC style: `@interface` / `@implementation` / `@protocol` and the
 * `- ()` / `+ ()` members sit at the SAME indentation, so those directives must
 * not increase the indent; `@namespace` is a real block and does.
 *
 *   node .vscode/extensions/tuzo-lang-support/test/language-config.test.js
 */

const assert = require('assert');
const fs = require('fs');
const path = require('path');

const UNIT = '    ';
const configPath = path.join(__dirname, '..', 'language-configuration.json');
const config = JSON.parse(fs.readFileSync(configPath, 'utf8'));
const rules = config.indentationRules;
const increase = new RegExp(rules.increaseIndentPattern);
const decrease = new RegExp(rules.decreaseIndentPattern);

const leading = (line) => line.slice(0, line.length - line.trimStart().length);
const blank = (line) => line.trim() === '';

const unshift = (indent) => (indent.length >= UNIT.length ? indent.slice(0, -UNIT.length) : '');

/** Nearest non-blank line at or above index `from`; -1 when there is none. */
function precedingLine(lines, from) {
  for (let i = from; i >= 0; i--) {
    if (!blank(lines[i])) return i;
  }
  return -1;
}

/**
 * Leading whitespace Enter gives the line after index `from`, i.e.
 * `getInheritIndentForLine` with `honorIntentialIndent = true`: inherit the
 * nearest non-blank line, one unit deeper when that line increases.
 */
function inheritIndent(lines, from) {
  const p = precedingLine(lines, from - 1);
  if (p < 0) return '';
  return increase.test(lines[p]) ? leading(lines[p]) + UNIT : leading(lines[p]);
}

/**
 * The indent a closer gets when its last character is typed, i.e.
 * `getIndentActionForType` → `getInheritIndentForLine(honorIntentialIndent=false)`
 * → unshift by one unless the ancestor that decided the indent itself increases.
 */
function closerIndent(lines, at) {
  const p = precedingLine(lines, at - 1);
  if (p < 0) return '';
  if (increase.test(lines[p])) return leading(lines[p]);
  if (decrease.test(lines[p])) return unshift(leading(lines[p]));
  for (let i = p; i >= 0; i--) {
    if (increase.test(lines[i])) return leading(lines[i]);
    if (decrease.test(lines[i])) return unshift(leading(lines[i]));
  }
  return unshift(leading(lines[0]));
}

/**
 * Type a document line by line: Enter gives the indent, then the text is typed,
 * which may re-indent a closer. Returns the resulting document.
 */
function typeDocument(spec) {
  const out = [];
  for (const raw of spec) {
    const text = raw.trimStart();
    let indent = inheritIndent(out, out.length);
    if (decrease.test(indent + text)) {
      indent = closerIndent(out, out.length);
    }
    out.push(indent + text);
  }
  return out;
}

const checks = [];
function check(name, fn) {
  checks.push({ name, fn });
}

// ── the rules themselves ─────────────────────────────────────────────────────

check('@interface / @implementation / @protocol do not increase the indent', () => {
  for (const line of [
    '@interface Foo : tuzo_root',
    '@interface Foo : tuzo_root <NPCopying>',
    '@implementation Foo',
    '@protocol Actuator',
    '    @interface Inner : tuzo_root',
  ]) {
    assert.ok(!increase.test(line), `must not indent after: ${line}`);
  }
});

check('@namespace still increases the indent', () => {
  assert.ok(increase.test('@namespace Board'));
  assert.ok(increase.test('    @namespace Nested'));
});

check('braces, parens and method headers still increase the indent', () => {
  for (const line of [
    '@interface Foo : tuzo_root {',
    '- (id)init {',
    'if (x) {',
    'int f(int a,',
  ]) {
    assert.ok(increase.test(line), `must indent after: ${line}`);
  }
  assert.ok(!increase.test('- (void)engage;'));
  assert.ok(!increase.test('+ (instancetype)alloc'));
});

check('@end keeps the indent it inherited; @endnamespace closes the block', () => {
  assert.ok(!decrease.test('@end'));
  assert.ok(!decrease.test('    @end'));
  assert.ok(decrease.test('@endnamespace'));
  assert.ok(decrease.test('    @endnamespace'));
  assert.ok(decrease.test('}'));
  assert.ok(decrease.test(')'));
});

// ── what the editor produces ────────────────────────────────────────────────

check('top-level class: members flush with @interface', () => {
  assert.deepStrictEqual(
    typeDocument([
      '@interface Foo : tuzo_root',
      '- (instancetype)init;',
      '- (void)dealloc;',
      '@end',
      '@implementation Foo',
      '- (id)init {',
      'return self;',
      '}',
      '@end',
    ]),
    [
      '@interface Foo : tuzo_root',
      '- (instancetype)init;',
      '- (void)dealloc;',
      '@end',
      '@implementation Foo',
      '- (id)init {',
      '    return self;',
      '}',
      '@end',
    ]
  );
});

check('@protocol members flush with the directive', () => {
  assert.deepStrictEqual(
    typeDocument(['@protocol Renderable', '- (void)render;', '@end']),
    ['@protocol Renderable', '- (void)render;', '@end']
  );
});

check('@namespace indents everything inside it exactly once', () => {
  assert.deepStrictEqual(
    typeDocument([
      '@namespace Board',
      '// ── @interface ──',
      '@interface Servo : tuzo_root {',
      'int _pin;',
      '}',
      '@property int angle;',
      '- (int)angle;',
      '@end',
      '@interface Other : tuzo_root',
      '- (void)x;',
      '@end',
      '@endnamespace',
    ]),
    [
      '@namespace Board',
      '    // ── @interface ──',
      '    @interface Servo : tuzo_root {',
      '        int _pin;',
      '    }',
      '    @property int angle;',
      '    - (int)angle;',
      '    @end',
      '    @interface Other : tuzo_root',
      '    - (void)x;',
      '    @end',
      '@endnamespace',
    ]
  );
});

check('ivars indent under the brace, @end returns to the class level', () => {
  assert.deepStrictEqual(
    typeDocument([
      '@interface Foo : tuzo_root {',
      'int a;',
      'int b;',
      '}',
      '- (void)bar;',
      '@end',
    ]),
    [
      '@interface Foo : tuzo_root {',
      '    int a;',
      '    int b;',
      '}',
      '- (void)bar;',
      '@end',
    ]
  );
});

// ── run ─────────────────────────────────────────────────────────────────────

let failed = 0;
for (const { name, fn } of checks) {
  try {
    fn();
  } catch (error) {
    failed++;
    process.exitCode = 1;
    console.error(`FAIL: ${name}\n  ${error.message.split('\n').join('\n  ')}`);
  }
}

if (!failed) {
  console.log(`language-config.test.js: all ${checks.length} checks passed`);
} else {
  console.error(`\nlanguage-config.test.js: ${failed}/${checks.length} checks failed`);
}
