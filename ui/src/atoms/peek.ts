// The body facts a peek shows: up to three per kind, in a fixed order, labelled with the
// engine's own field names. Reference values show derived titles, enums stay mono.
import type { Graph } from '../ael/graph';
import { type EntityKey, keyOf } from '../ael/keys';
import { bodyOf, type ShowEntityDetail } from '../ael/schema';
import { titleOf } from '../ael/title';

interface PeekFact {
  field: string;
  value: string;
  mono: boolean;
}

type Value = string | EntityKey | readonly EntityKey[] | undefined;

const PEEK_FACTS = 3;

export function peekFacts(detail: ShowEntityDetail, graph: Graph): PeekFact[] {
  const name = (key: EntityKey) => {
    const target = graph.get(key)?.entity;
    return target === undefined ? keyOf(key) : titleOf(target).text;
  };
  const fact = (field: string, value: Value, mono = false): PeekFact[] => {
    if (value === undefined || value === '') return [];
    if (typeof value === 'string') return [{ field, value, mono }];
    const keys = Array.isArray(value) ? value : [value];
    return keys.length === 0 ? [] : [{ field, value: keys.map(name).join(', '), mono: false }];
  };
  const body = bodyOf(detail.entity.body);
  const facts = (() => {
    switch (body.kind) {
      case 'requirement':
        return [];
      case 'constraint':
      case 'invariant':
        return [...fact('category', body.spec.category, true), ...fact('scope', body.spec.scope)];
      case 'measure':
        return [...fact('unit', body.spec.unit, true), ...fact('scope', body.spec.scope)];
      case 'component':
        return [
          ...fact('parent', body.spec.parent),
          ...fact('runtime', body.spec.runtime, true),
          ...fact('visibility', body.spec.visibility, true),
        ];
      case 'interface':
        return fact('mechanism', body.spec.mechanism, true);
      case 'state':
        return [
          ...fact('component', body.spec.component),
          ...fact('form', body.spec.form, true),
          ...fact('access', body.spec.access, true),
        ];
      case 'operation':
        return [
          ...fact('component', body.spec.component),
          ...fact('reads', body.spec.reads),
          ...fact('writes', body.spec.writes),
        ];
      case 'flow':
        return [
          ...fact('mode', body.spec.mode, true),
          ...fact('trigger', body.spec.trigger),
          ...fact('watches', body.spec.watches),
        ];
      case 'config':
        return [
          ...fact('component', body.spec.component),
          ...fact('set_at', body.spec.set_at, true),
          ...fact('default', body.spec.default, true),
        ];
      case 'decision':
        return [...fact('governs', body.spec.governs), ...fact('assumes', body.spec.assumes)];
      case 'tradeoff':
        return [...fact('via', body.spec.via), ...fact('assumes', body.spec.assumes)];
      case 'assumption':
        return fact('status', body.spec.status, true);
    }
  })();
  return facts.slice(0, PEEK_FACTS);
}
