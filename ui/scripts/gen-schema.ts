import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { repoRoot, runAel } from './engine.ts';

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Schema = boolean | Shape;
type Shape = {
  $defs?: Record<string, Schema>;
  $ref?: string;
  $schema?: string;
  title?: string;
  type?: string | string[];
  const?: Json;
  enum?: Json[];
  properties?: Record<string, Schema>;
  required?: string[];
  additionalProperties?: Schema;
  unevaluatedProperties?: false;
  items?: Schema;
  uniqueItems?: boolean;
  minItems?: number;
  maxItems?: number;
  minimum?: number;
  maximum?: number;
  anyOf?: Schema[];
  oneOf?: Schema[];
  allOf?: Schema[];
};

// Node provides these JSON methods beyond the Workbench's ES2024 type definitions.
const exactJson = JSON as JSON & {
  isRawJSON(value: unknown): boolean;
  rawJSON(source: string): object;
  parse(
    text: string,
    reviver: (key: string, value: unknown, context: { source?: string }) => unknown,
  ): unknown;
};

/** Orders two strings by UTF-16 code unit, the order `<` compares them in. */
function compareCodeUnits(left: string, right: string): number {
  if (left < right) {
    return -1;
  }
  if (left === right) {
    return 0;
  }
  return 1;
}

function sortedJson(_key: string, value: unknown): unknown {
  if (
    value === null ||
    typeof value !== 'object' ||
    Array.isArray(value) ||
    exactJson.isRawJSON(value)
  ) {
    return value;
  }
  return Object.fromEntries(
    Object.entries(value).sort(([left], [right]) => compareCodeUnits(left, right)),
  );
}

function assertKeywords(schema: Shape, supported: string[]) {
  for (const key of Object.keys(schema)) {
    if (
      !supported.includes(key) &&
      !['$defs', '$schema', 'default', 'description', 'format', 'title'].includes(key)
    ) {
      throw new Error(`Unsupported JSON Schema keyword ${key}: ${JSON.stringify(schema)}`);
    }
  }
}

function refName(ref: string): string {
  const match = /^#\/\$defs\/([A-Z][\w]*)$/.exec(ref);
  if (!match?.[1]) {
    throw new Error(`Unsupported schema reference ${ref}`);
  }
  return match[1];
}

function literals(values: Json[]): string {
  if (values.length === 0 || values.some((value) => typeof value === 'object' && value !== null)) {
    throw new Error(`Unsupported schema literals ${JSON.stringify(values)}`);
  }
  if (values.length === 1) {
    return `z.literal(${JSON.stringify(values[0])})`;
  }
  return `z.${values.every((value) => typeof value === 'string') ? 'enum' : 'literal'}(${JSON.stringify(values)})`;
}

function discriminator(branches: Schema[]): string | undefined {
  const [first] = branches;
  if (typeof first !== 'object' || !first.properties) {
    return;
  }
  return Object.keys(first.properties).find((key) => {
    const tags = new Set<string>();
    for (const branch of branches) {
      if (typeof branch !== 'object' || !branch.required?.includes(key)) {
        return false;
      }
      const tag = branch.properties?.[key];
      if (typeof tag !== 'object' || typeof tag.const !== 'string' || tags.has(tag.const)) {
        return false;
      }
      tags.add(tag.const);
    }
    return true;
  });
}

// Branches of a closed composite evaluate properties on the same JSON object.
function mergeObjectParts(parts: Schema[]): Shape {
  const fields = new Map<string, Schema>();
  const required = new Set<string>();
  for (const part of parts) {
    if (typeof part !== 'object' || part.type !== 'object') {
      throw new Error(`Expected an object in a closed composite: ${JSON.stringify(part)}`);
    }
    assertKeywords(part, ['type', 'properties', 'required']);
    for (const name of part.required ?? []) {
      required.add(name);
    }
    for (const [name, field] of Object.entries(part.properties ?? {})) {
      const prior = fields.get(name);
      fields.set(name, prior === undefined ? field : { allOf: [prior, field] });
    }
  }
  return {
    type: 'object',
    properties: Object.fromEntries(fields),
    required: [...required],
    additionalProperties: false,
  };
}

function compose(schema: Shape, render: (node: Schema) => string): string | undefined {
  const { oneOf, anyOf, allOf, unevaluatedProperties, ...base } = schema;
  const branches = oneOf ?? anyOf ?? allOf;
  if (!branches) {
    return;
  }
  if ([oneOf, anyOf, allOf].filter(Boolean).length !== 1 || branches.length === 0) {
    throw new Error(`Unsupported schema composition: ${JSON.stringify(schema)}`);
  }

  if (unevaluatedProperties === false) {
    if (allOf) {
      return render(mergeObjectParts([base, ...allOf]));
    }
    // If branches overlap, the set of evaluated properties can depend on multiple matches.
    if (!oneOf || !discriminator(branches)) {
      throw new Error(
        `Expected tagged alternatives in a closed composite: ${JSON.stringify(schema)}`,
      );
    }
  } else {
    assertKeywords(base, []);
  }

  const variants =
    unevaluatedProperties === false
      ? branches.map((branch) => mergeObjectParts([base, branch]))
      : branches;
  const [first, ...rest] = variants.map(render);
  if (first === undefined) {
    throw new Error('Empty schema composition');
  }
  if (allOf) {
    return rest.reduce((left, right) => `z.intersection(${left}, ${right})`, first);
  }

  const tags = variants.map((branch) => (typeof branch === 'object' ? branch.const : undefined));
  if (
    tags.every((tagValue) => typeof tagValue === 'string') &&
    new Set(tags).size === tags.length
  ) {
    return literals(tags);
  }
  const options = `[${[first, ...rest].join(',')}]`;
  const tag = discriminator(variants);
  if (tag) {
    return `z.discriminatedUnion(${JSON.stringify(tag)}, ${options})`;
  }
  return `z.${oneOf ? 'xor' : 'union'}(${options})`;
}

function renderSchema(schema: Schema, dependency: (name: string) => string): string {
  if (typeof schema === 'boolean') {
    return schema ? 'jsonValue' : 'z.never()';
  }
  const render = (node: Schema) => renderSchema(node, dependency);
  const composite = compose(schema, render);
  if (composite) {
    return composite;
  }

  if (schema.$ref) {
    assertKeywords(schema, ['$ref']);
    return dependency(refName(schema.$ref));
  }
  if (schema.const !== undefined || schema.enum !== undefined) {
    assertKeywords(schema, ['type', 'const', 'enum']);
    return literals(schema.const === undefined ? (schema.enum ?? []) : [schema.const]);
  }
  if (Array.isArray(schema.type)) {
    const [type, ...rest] = schema.type.filter((typeName) => typeName !== 'null');
    if (!type || rest.length || !schema.type.includes('null')) {
      throw new Error(`Unsupported schema types: ${JSON.stringify(schema.type)}`);
    }
    return `${render({ ...schema, type })}.nullable()`;
  }
  switch (schema.type) {
    case 'string':
    case 'boolean':
    case 'null':
      assertKeywords(schema, ['type']);
      return `z.${schema.type}()`;
    case 'integer':
    case 'number': {
      assertKeywords(schema, ['type', 'minimum', 'maximum']);
      let result = 'z.number()';
      if (schema.minimum !== undefined) {
        result += `.min(${schema.minimum})`;
      }
      if (schema.maximum !== undefined) {
        result += `.max(${schema.maximum})`;
      }
      // JSON Schema integers include values beyond JavaScript's safe integer range.
      if (schema.type === 'integer') {
        result += ".refine(Number.isInteger, 'Expected an integer')";
      }
      return result;
    }
    case 'array': {
      assertKeywords(schema, ['type', 'items', 'minItems', 'maxItems', 'uniqueItems']);
      let result = `z.array(${render(schema.items ?? true)})`;
      if (schema.minItems !== undefined) {
        result += `.min(${schema.minItems})`;
      }
      if (schema.maxItems !== undefined) {
        result += `.max(${schema.maxItems})`;
      }
      if (schema.uniqueItems) {
        result += ".refine(uniqueItems, 'Expected unique items')";
      }
      return result;
    }
    case 'object': {
      assertKeywords(schema, ['type', 'properties', 'required', 'additionalProperties']);
      const fields = Object.entries(schema.properties ?? {});
      if (schema.additionalProperties === false) {
        const required = new Set(schema.required);
        const shape = fields.map(
          ([name, field]) =>
            `${JSON.stringify(name)}: ${render(field)}${required.has(name) ? '' : '.optional()'}`,
        );
        return `z.strictObject({${shape.join(',')}})`;
      }
      if (
        fields.length === 0 &&
        !schema.required?.length &&
        schema.additionalProperties !== undefined
      ) {
        return `safeRecord(${render(schema.additionalProperties)})`;
      }
      break;
    }
  }
  throw new Error(`Unsupported JSON Schema: ${JSON.stringify(schema)}`);
}

function format(path: string, input: string): string {
  const biome = createRequire(import.meta.url).resolve('@biomejs/biome/bin/biome');
  return execFileSync(process.execPath, [biome, 'format', `--stdin-file-path=${path}`], {
    cwd: fileURLToPath(new URL('..', import.meta.url)),
    input,
    encoding: 'utf8',
  });
}

export function generateSchemas(stdout: string): { json: string; typescript: string } {
  const lossless = exactJson.parse(
    stdout,
    (_key: string, value: unknown, { source }: { source?: string }) =>
      source !== undefined &&
      typeof value === 'number' &&
      Number.isInteger(value) &&
      !Number.isSafeInteger(value)
        ? exactJson.rawJSON(source)
        : value,
  );
  const canonical = JSON.stringify(lossless, sortedJson, 2);
  const registry = JSON.parse(canonical) as Record<string, Shape>;
  const schemas = new Map<string, Schema>();
  function add(name: string, schema: Schema) {
    const previous = schemas.get(name);
    if (previous !== undefined && JSON.stringify(previous) !== JSON.stringify(schema)) {
      throw new Error(`Conflicting schemas for ${name}`);
    }
    schemas.set(name, schema);
  }
  for (const [name, { $defs, $schema, title, ...schema }] of Object.entries(registry)) {
    if ($schema !== 'https://json-schema.org/draft/2020-12/schema' || title !== name) {
      throw new Error(`Unexpected schema dialect or title for ${name}`);
    }
    add(name, schema);
    for (const [def, value] of Object.entries($defs ?? {})) {
      add(def, value);
    }
  }

  const output = new Map<string, string>();
  const pending = new Set<string>();
  function emit(name: string): string {
    if (output.has(name)) {
      return name;
    }
    if (pending.has(name)) {
      throw new Error(`Recursive schema requires an explicit type: ${name}`);
    }
    const schema = schemas.get(name);
    if (schema === undefined) {
      throw new Error(`Missing schema definition ${name}`);
    }
    pending.add(name);
    const expression = renderSchema(schema, emit);
    pending.delete(name);
    output.set(
      name,
      `export const ${name} = ${expression};\nexport type ${name} = z.infer<typeof ${name}>;`,
    );
    return name;
  }
  for (const name of [...schemas.keys()].sort()) {
    emit(name);
  }

  const validators = [...output.values()].join('\n\n');
  const needsJson = validators.includes('jsonValue');
  const records =
    needsJson || validators.includes('safeRecord(')
      ? `// Validate entries as tuples so every own map key can be copied as data.
export function safeRecord<Output>(value: z.ZodType<Output>) {
  return z.preprocess((input) => {
    if (input === null || typeof input !== 'object' || Array.isArray(input)) {
      return undefined;
    }
    const prototype = Object.getPrototypeOf(input);
    if (prototype !== Object.prototype && prototype !== null) {
      return undefined;
    }
    return Object.entries(input);
  }, z.array(z.tuple([z.string(), value])).transform((entries) => Object.fromEntries<Output>(entries)));
}

`
      : '';
  const json = needsJson
    ? `const jsonValue: z.ZodType<z.infer<ReturnType<typeof z.json>>> = z.lazy(() =>
  z.union([z.null(), z.boolean(), z.number(), z.string(), z.array(jsonValue), safeRecord(jsonValue)]),
);

`
    : '';
  const unique = validators.includes('.refine(uniqueItems,')
    ? `function uniqueItems(items: unknown[]): boolean {
  const keys = items.map((item) => JSON.stringify(item, (_key, value: unknown) =>
    value === null || typeof value !== 'object' || Array.isArray(value)
      ? value
      : Object.fromEntries(Object.keys(value).sort().map((key) => [key, Reflect.get(value, key)])),
  ));
  return new Set(keys).size === items.length;
}
`
    : '';
  return {
    json: format('src/ael/schemas.generated.json', canonical),
    typescript: format(
      'src/ael/schema.generated.ts',
      `// Generated by bun run gen:schema.\nimport { z } from 'zod';\n\n${records}${json}${unique}${validators}\n`,
    ),
  };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1])) {
  const { code, stdout, stderr } = await runAel(repoRoot(), ['dev', 'json-schema', '--all']);
  if (code !== 0) {
    throw new Error(`ael dev json-schema --all exited with ${code}: ${stderr}`);
  }
  const generated = generateSchemas(stdout);
  writeFileSync(new URL('../src/ael/schemas.generated.json', import.meta.url), generated.json);
  writeFileSync(new URL('../src/ael/schema.generated.ts', import.meta.url), generated.typescript);
}
