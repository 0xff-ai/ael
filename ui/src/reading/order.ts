// The reading document's order: the same entities arranged as nested sections three ways (by
// facet, by component, by file). Pure functions of the graph; every order places every entity
// exactly once, so the document, the Explorer, the sidemap and [ / ] all agree on one sequence.
import type { Graph } from '../ael/graph';
import type { EntityKey, EntityKind, Layer } from '../ael/keys';
import { KIND_ORDER, keyOf, kindPlural, LAYER_ORDER, layerOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import type { Order } from '../ael/search';
import { ORDERS } from '../ael/search';
import { titleOf } from '../ael/title';

export { kindPlural, ORDERS, type Order };

/**
 * The UI's one word for the spec's four-way split (intent, architecture, behavior, reasoning),
 * which the engine and the code call a layer. "Layer" reads as an architectural layer, so the
 * UI says this instead; renaming it is this one line.
 */
const FACET = 'Facet';

/** The Explorer's grouping switch. */
export const ORDER_SHORT: Record<Order, string> = {
  layer: FACET,
  component: 'Component',
  file: 'File',
};

export const ORDER_LABEL: Record<Order, string> = {
  layer: `By ${FACET.toLowerCase()}`,
  component: 'By component',
  file: 'By file',
};

export interface Section {
  /** Unique within one order's tree; also the element id stem of its heading. */
  id: string;
  title: string;
  /** Kind sections: the kind whose icon and colour the heading carries. */
  kind?: EntityKind;
  /** Facet sections and kind sections: the facet (the engine's layer). */
  layer?: Layer;
  /** File sections: the spec source path (null: entities the engine gave no location). */
  file?: string | null;
  /** Component order: the component this section is about. It reads first and is not in `items`. */
  lead?: ShowEntityDetail;
  items: ShowEntityDetail[];
  sections: Section[];
}

const LAYER_TITLE: Record<Layer, string> = {
  intent: 'Intent',
  architecture: 'Architecture',
  behavior: 'Behavior',
  reasoning: 'Reasoning',
};

/** Entities in reading order: a section's lead, its items, then its subsections. */
export function entitiesOf(sections: readonly Section[]): ShowEntityDetail[] {
  return sections.flatMap((s) => [
    ...(s.lead === undefined ? [] : [s.lead]),
    ...s.items,
    ...entitiesOf(s.sections),
  ]);
}

/** The sections from the root down to the one that places `key`; empty when none does. */
export function sectionPath(sections: readonly Section[], key: string): Section[] {
  for (const s of sections) {
    const own =
      (s.lead !== undefined && keyOf(s.lead.entity.key) === key) ||
      s.items.some((d) => keyOf(d.entity.key) === key);
    if (own) {
      return [s];
    }
    const inner = sectionPath(s.sections, key);
    if (inner.length > 0) {
      return [s, ...inner];
    }
  }
  return [];
}

/** Facet › kind sections over `entities`, which must be in graph order. */
function byLayer(entities: readonly ShowEntityDetail[], prefix = ''): Section[] {
  return LAYER_ORDER.flatMap((layer) => {
    const kinds = KIND_ORDER.filter((k) => layerOf(k) === layer).flatMap((kind): Section[] => {
      const items = entities.filter((d) => d.entity.key.kind === kind);
      return items.length === 0
        ? []
        : [
            {
              id: `${prefix}kind.${kind}`,
              title: kindPlural(kind),
              kind,
              layer,
              items,
              sections: [],
            },
          ];
    });
    return kinds.length === 0
      ? []
      : [
          {
            id: `${prefix}layer.${layer}`,
            title: LAYER_TITLE[layer],
            layer,
            items: [],
            sections: kinds,
          },
        ];
  });
}

/**
 * The component an entity belongs to, from the graph's edges: states and operations
 * by `owner`, interfaces by the first component (graph order) that `implements` them.
 * Everything else (intent, reasoning, flows) belongs to no component.
 */
function homeOf(graph: Graph, implementer: Map<string, EntityKey>, d: ShowEntityDetail) {
  const { key } = d.entity;
  switch (key.kind) {
    case 'state':
    case 'operation':
      return graph.outgoing(key, 'owner')[0]?.dst;
    case 'interface':
      return implementer.get(keyOf(key));
    default:
      return undefined;
  }
}

function byComponent(graph: Graph): Section[] {
  const known = (k: EntityKey | undefined) => k !== undefined && graph.get(k) !== undefined;
  const implementer = new Map<string, EntityKey>();
  for (const c of graph.byKind('component')) {
    for (const e of graph.outgoing(c.entity.key, 'implements')) {
      if (!implementer.has(keyOf(e.dst))) {
        implementer.set(keyOf(e.dst), c.entity.key);
      }
    }
  }
  // `null`: no known home (loose entities) or no known parent (root components).
  const under = (k: EntityKey | undefined) => (k !== undefined && known(k) ? keyOf(k) : null);
  const owned = Map.groupBy(
    graph.all.filter((d) => d.entity.key.kind !== 'component'),
    (d) => under(homeOf(graph, implementer, d)),
  );
  const loose = owned.get(null) ?? [];
  const components = graph.byKind('component');
  const childrenOf = Map.groupBy(components, (c) =>
    under(graph.outgoing(c.entity.key, 'parent')[0]?.dst),
  );
  const seen = new Set<string>();
  const place = (c: ShowEntityDetail): Section => {
    const key = keyOf(c.entity.key);
    seen.add(key);
    const subsections: Section[] = [];
    for (const child of childrenOf.get(key) ?? []) {
      if (!seen.has(keyOf(child.entity.key))) {
        subsections.push(place(child));
      }
    }
    return {
      id: `component.${c.entity.key.id}`,
      title: titleOf(c.entity).text,
      lead: c,
      items: owned.get(key) ?? [],
      sections: subsections,
    };
  };
  const top: Section[] = [];
  for (const root of childrenOf.get(null) ?? []) {
    top.push(place(root));
  }
  // Anything a parent cycle kept unreachable from a root is placed in graph order.
  for (const c of components) {
    if (!seen.has(keyOf(c.entity.key))) {
      top.push(place(c));
    }
  }
  return [...top, ...byLayer(loose, 'loose.')];
}

function byFile(graph: Graph): Section[] {
  const files = Map.groupBy(graph.all, (d) => d.entity.loc?.file ?? null);
  const paths = [...files.keys()].filter((f) => f !== null).sort();
  const line = (d: ShowEntityDetail) => d.entity.loc?.line ?? 0;
  const sections: Section[] = paths.map((file) => ({
    id: `file.${file}`,
    title: file,
    file,
    // Stable sort: entities on the same line keep graph order.
    items: [...(files.get(file) ?? [])].sort((a, b) => line(a) - line(b)),
    sections: [],
  }));
  const unplaced = files.get(null);
  if (unplaced !== undefined) {
    sections.push({
      id: 'file.none',
      title: 'No source location',
      file: null,
      items: unplaced,
      sections: [],
    });
  }
  return sections;
}

export function orderDocument(graph: Graph, order: Order): Section[] {
  switch (order) {
    case 'layer':
      return byLayer(graph.all);
    case 'component':
      return byComponent(graph);
    case 'file':
      return byFile(graph);
  }
}
