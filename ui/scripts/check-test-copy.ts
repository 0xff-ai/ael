// Fails when a test expects text that the UI source contains, so that rewording a label cannot
// break a test. Tests identify an element by role, accessible name or test ID, and assert state.
import { globSync, readFileSync } from 'node:fs';
import { sep } from 'node:path';
import type { ESTree } from 'vite';
import { parseSync, Visitor } from 'vite';

/** Calls that compare their arguments with text on the page. */
const PAGE_CALLS = [
  'getByText',
  'toContainText',
  'toHaveText',
  'toHaveTextContent',
  'toMatchTextContent',
];
/** Calls that compare any value. One word may be an identifier here, so only phrases count. */
const VALUE_CALLS = [
  'toBe',
  'toContain',
  'toContainEqual',
  'toEqual',
  'toMatch',
  'toMatchObject',
  'toStrictEqual',
];
/** Attributes whose value no reader sees. */
const HIDDEN_ATTRIBUTE = /^(className|style|key|id|role|type|data-.*)$/;

const normalize = (text: string) => text.replaceAll(/\s+/g, ' ').trim();
/** Two or more words, or one capitalized word: identifiers and enum values are not copy. */
const isCopy = (text: string) => /[a-z] [A-Za-z]/.test(text) || /^[A-Z][a-z]+$/.test(text);
/** `copy` is all of `expected`, or either one holds the other as a phrase. */
const overlaps = (copy: string, expected: string) =>
  copy === expected ||
  (expected.includes(' ') && copy.includes(expected)) ||
  (copy.includes(' ') && expected.includes(copy));

const files = globSync('{src,e2e}/**/*.{ts,tsx}').map((file) => file.split(sep).join('/'));
const isTest = (file: string) => /\.(test|spec)\.tsx?$/.test(file);
const isUi = (file: string) =>
  file.startsWith('src/') && !isTest(file) && !/^src\/(testing|ael\/schema)/.test(file);

/** The file that first shows each text. */
const copySource = new Map<string, string>();
for (const file of files.filter(isUi)) {
  const add = (raw: string) => {
    const text = normalize(raw);
    if (isCopy(text) && !copySource.has(text)) {
      copySource.set(text, file);
    }
  };
  let hidden = 0;
  const isHidden = (node: ESTree.JSXAttribute) => HIDDEN_ATTRIBUTE.test(String(node.name.name));
  new Visitor({
    JSXAttribute: (node) => {
      hidden += Number(isHidden(node));
    },
    'JSXAttribute:exit': (node) => {
      hidden -= Number(isHidden(node));
    },
    JSXText: (node) => add(node.value),
    Literal: (node) => {
      if (hidden === 0 && typeof node.value === 'string') {
        add(node.value);
      }
    },
    TemplateElement: (node) => {
      if (hidden === 0) {
        add(node.value.cooked ?? '');
      }
    },
  }).visit(parseSync(file, readFileSync(file, 'utf8')).program);
}

const findings: string[] = [];
for (const file of files.filter(isTest)) {
  const source = readFileSync(file, 'utf8');
  /** The calls that enclose the current node, innermost last, with where their arguments begin. */
  const calls: { name: string; argsStart: number }[] = [];
  new Visitor({
    CallExpression: ({ callee }) => {
      const isNamed = callee.type === 'MemberExpression' && !callee.computed;
      calls.push({
        name: isNamed && callee.property.type === 'Identifier' ? callee.property.name : '',
        argsStart: callee.end,
      });
    },
    'CallExpression:exit': () => {
      calls.pop();
    },
    Literal: (node) => {
      const raw = 'regex' in node ? node.regex.pattern.replaceAll('\\', '') : node.value;
      if (typeof raw !== 'string') {
        return;
      }
      const expected = normalize(raw);
      const active = calls.filter((call) => node.start >= call.argsStart);
      const compared =
        active.some((call) => PAGE_CALLS.includes(call.name)) ||
        (expected.includes(' ') && active.some((call) => VALUE_CALLS.includes(call.name)));
      const match = compared && copySource.entries().find(([copy]) => overlaps(copy, expected));
      if (match) {
        const line = source.slice(0, node.start).split('\n').length;
        findings.push(`${file}:${line} expects "${expected}", which is text in ${match[1]}`);
      }
    },
  }).visit(parseSync(file, source).program);
}

if (findings.length > 0) {
  console.error(findings.join('\n'));
  console.error(
    '\nAssert the state instead, or find the element by role, accessible name or test ID.',
  );
  process.exit(1);
}
console.log(`test copy ok: ${files.filter(isTest).length} test files`);
