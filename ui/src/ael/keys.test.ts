import { describe, expect, it } from 'vitest';
import { KIND_ORDER, keyOf, LAYER_ORDER, layerOf, parseKey } from './keys';
import { EntityKind } from './schema.generated';

describe('keys', () => {
  it('round-trips every kind through the canonical string form', () => {
    for (const kind of KIND_ORDER) {
      const key = { kind, id: 'some_id-2' };
      expect(parseKey(keyOf(key))).toEqual(key);
    }
  });

  it('keeps dots after the first in the id', () => {
    expect(parseKey('interface.v1.wire')).toEqual({ kind: 'interface', id: 'v1.wire' });
  });

  it.each([
    '',
    'operation',
    'operation.',
    '.run_check',
    'Operation.run_check',
    'widget.x',
    'toString.x',
  ])('rejects %j', (s) => expect(parseKey(s)).toBeNull());

  it('orders kinds by layer', () => {
    const layers = KIND_ORDER.map(layerOf);
    const ranks = layers.map((l) => LAYER_ORDER.indexOf(l));
    expect(ranks).toEqual([...ranks].sort((a, b) => a - b));
    expect(new Set(layers)).toEqual(new Set(LAYER_ORDER));
  });
});

describe('KIND_ORDER', () => {
  it('is the generated schema’s kinds, in its order', () => {
    expect(KIND_ORDER).toEqual(EntityKind.options);
  });
});
