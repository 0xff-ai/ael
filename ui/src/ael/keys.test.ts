import { describe, expect, it } from 'vitest';
import { KIND_ORDER, kindPlural, LAYER_ORDER, layerOf, parseKey } from './keys';
import { EntityKind } from './schema.generated';

// `properties.test.ts` fuzzes the `<kind>.<id>` round trip and the rejected forms; what is left
// here are the names its generators cannot draw and the two tables that must not drift.
describe('keys', () => {
  it('keeps dots after the first in the id', () => {
    expect(parseKey('interface.v1.wire')).toEqual({ kind: 'interface', id: 'v1.wire' });
  });

  it.each(['', 'toString.x', '.run_check', 'operation.', 'widget.x'])('rejects %j', (s) => {
    expect(parseKey(s)).toBeNull();
  });

  it('groups every kind under a layer, layers in order', () => {
    const ranks = KIND_ORDER.map((kind) => LAYER_ORDER.indexOf(layerOf(kind)));
    expect(ranks).toEqual([...ranks].sort((a, b) => a - b));
    expect(new Set(ranks)).toEqual(new Set(LAYER_ORDER.map((_, i) => i)));
  });

  it('heads every kind apart from the others', () => {
    expect(new Set(KIND_ORDER.map(kindPlural)).size).toBe(KIND_ORDER.length);
  });

  // `KIND_ORDER` is spelled out so the atlas need not load zod; the schema is its source.
  it('is the generated schema’s kinds, in its order', () => {
    expect(KIND_ORDER).toEqual(EntityKind.options);
  });
});
