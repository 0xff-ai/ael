// The body facts a peek shows: up to three per kind, in a fixed order, under the names the document
// gives them. Reference values show derived titles, enums stay mono.
import type { Graph } from '../ael/graph';
import type { EntityKey } from '../ael/keys';
import { keyOf } from '../ael/keys';
import { regimeText } from '../ael/regime';
import type { ShowEntityDetail } from '../ael/schema';
import { bodyOf, triggerSource } from '../ael/schema';
import { titleOf } from '../ael/title';

interface PeekFact {
  /** The body field it reads. */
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
    if (value === undefined || value === '') {
      return [];
    }
    if (typeof value === 'string') {
      return [{ field, value, mono }];
    }
    const keys = [
      ...new Map((Array.isArray(value) ? value : [value]).map((k) => [keyOf(k), k])).values(),
    ];
    return keys.length === 0 ? [] : [{ field, value: keys.map(name).join(', '), mono: false }];
  };
  const body = bodyOf(detail.entity.body);
  const facts = (() => {
    switch (body.kind) {
      case 'requirement':
        return [];
      case 'invariant':
        return [
          ...fact('holds_in', body.spec.holds_in?.map(regimeText).join(', or ')),
          ...fact('category', body.spec.category, true),
          ...fact('scope', body.spec.scope),
        ];
      case 'component':
        return fact('parent', body.spec.parent);
      case 'extern':
        return fact('implements', body.spec.implements);
      case 'interface':
        return fact('mechanism', body.spec.mechanism, true);
      case 'state':
        return [
          ...fact('owner', body.spec.owner),
          ...fact('access', body.spec.access, true),
          ...fact('durability', body.spec.guarantees.durability),
        ];
      case 'operation':
        return [
          ...fact('owner', body.spec.owner),
          ...fact('reads', body.spec.reads),
          ...fact('writes', body.spec.writes),
        ];
      case 'flow':
        return fact('triggered_by', body.spec.triggered_by?.map(triggerSource));
      case 'decision':
        return [...fact('affects', body.spec.affects), ...fact('assumes', body.spec.assumes)];
      case 'tradeoff':
        return [...fact('via', body.spec.via), ...fact('assumes', body.spec.assumes)];
      case 'assumption':
        return [];
    }
  })();
  return facts.slice(0, PEEK_FACTS);
}
