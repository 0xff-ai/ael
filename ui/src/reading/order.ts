// The reading document's order: the same entities arranged as nested sections three ways (by
// component, by facet, by file). Pure functions of the graph; every order places every entity
// exactly once, so the document, the Explorer, the sidemap and [ / ] all agree on one sequence.
import { isExternal } from '../ael/body';
import type { Graph } from '../ael/graph';
import { byDeclaration } from '../ael/graph';
import type { EntityKey, EntityKind, Layer } from '../ael/keys';
import { KIND_ORDER, keyOf, kindPlural, LAYER_ORDER, layerOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import type { Order } from '../ael/search';
import { DEFAULT_ORDER, ORDERS } from '../ael/search';
import { titleOf } from '../ael/title';

export { DEFAULT_ORDER, kindPlural, ORDERS, type Order };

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
  return sections.flatMap((section) => [
    ...(section.lead === undefined ? [] : [section.lead]),
    ...section.items,
    ...entitiesOf(section.sections),
  ]);
}

/** The sections from the root down to the one that places `key`; empty when none does. */
export function sectionPath(sections: readonly Section[], key: string): Section[] {
  for (const section of sections) {
    const own =
      (section.lead !== undefined && keyOf(section.lead.entity.key) === key) ||
      section.items.some((detail) => keyOf(detail.entity.key) === key);
    if (own) {
      return [section];
    }
    const inner = sectionPath(section.sections, key);
    if (inner.length > 0) {
      return [section, ...inner];
    }
  }
  return [];
}

/** The components that hold `key`, outermost first; empty for what belongs to no component. */
export const holdersOf = (graph: Graph, key: string): EntityKey[] =>
  sectionPath(byComponent(graph), key)
    .flatMap(({ lead }) => lead?.entity.key ?? [])
    .filter((holder) => keyOf(holder) !== key);

/** Facet › kind sections over `entities`, which must be in graph order. */
function byLayer(entities: readonly ShowEntityDetail[]): Section[] {
  return LAYER_ORDER.flatMap((layer) => {
    const kinds = KIND_ORDER.filter((entityKind) => layerOf(entityKind) === layer).flatMap(
      (kind): Section[] => {
        const items = entities.filter((detail) => detail.entity.key.kind === kind);
        return items.length === 0
          ? []
          : [
              {
                id: `kind.${kind}`,
                title: kindPlural(kind),
                kind,
                layer,
                items,
                sections: [],
              },
            ];
      },
    );
    return kinds.length === 0
      ? []
      : [
          {
            id: `layer.${layer}`,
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
function homeOf(graph: Graph, implementer: Map<string, EntityKey>, detail: ShowEntityDetail) {
  const { key } = detail.entity;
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

/**
 * Intent, then every component with what it owns, its child components within it, then the rest by
 * facet.
 */
function byComponent(graph: Graph): Section[] {
  const known = (entityKey: EntityKey | undefined) =>
    entityKey !== undefined && graph.get(entityKey) !== undefined;
  const implementer = new Map<string, EntityKey>();
  for (const detail of graph.byKind('component')) {
    for (const edge of graph.outgoing(detail.entity.key, 'implements')) {
      if (!implementer.has(keyOf(edge.dst))) {
        implementer.set(keyOf(edge.dst), detail.entity.key);
      }
    }
  }
  // `null`: no known home (loose entities) or no known parent (root components).
  const under = (entityKey: EntityKey | undefined) =>
    entityKey !== undefined && known(entityKey) ? keyOf(entityKey) : null;
  const owned = Map.groupBy(
    graph.all.filter((detail) => detail.entity.key.kind !== 'component'),
    (detail) => under(homeOf(graph, implementer, detail)),
  );
  const loose = owned.get(null) ?? [];
  // As the spec declares them, what the system depends on and does not own after the rest.
  const components = graph
    .byKind('component')
    .toSorted(
      (a, b) =>
        Number(isExternal(a.entity.body)) - Number(isExternal(b.entity.body)) ||
        byDeclaration(a, b),
    );
  const childrenOf = Map.groupBy(components, (detail) =>
    under(graph.outgoing(detail.entity.key, 'parent')[0]?.dst),
  );
  const seen = new Set<string>();
  const place = (detail: ShowEntityDetail): Section => {
    const key = keyOf(detail.entity.key);
    seen.add(key);
    const subsections: Section[] = [];
    for (const child of childrenOf.get(key) ?? []) {
      if (!seen.has(keyOf(child.entity.key))) {
        subsections.push(place(child));
      }
    }
    return {
      id: `component.${detail.entity.key.id}`,
      title: titleOf(detail.entity).text,
      lead: detail,
      items: owned.get(key) ?? [],
      sections: subsections,
    };
  };
  const top: Section[] = [];
  for (const root of childrenOf.get(null) ?? []) {
    top.push(place(root));
  }
  // Anything a parent cycle kept unreachable from a root is placed in the same order.
  for (const detail of components) {
    if (!seen.has(keyOf(detail.entity.key))) {
      top.push(place(detail));
    }
  }
  const rest = byLayer(loose);
  return [
    ...rest.filter(({ layer }) => layer === 'intent'),
    ...top,
    ...rest.filter(({ layer }) => layer !== 'intent'),
  ];
}

function byFile(graph: Graph): Section[] {
  const files = Map.groupBy(graph.all, (detail) => detail.entity.loc?.file ?? null);
  const paths = [...files.keys()].filter((file) => file !== null).sort();
  const line = (detail: ShowEntityDetail) => detail.entity.loc?.line ?? 0;
  const sections: Section[] = paths.map((file) => ({
    id: `file.${file}`,
    title: file,
    file,
    // Stable sort: entities on the same line keep graph order.
    items: (files.get(file) ?? []).toSorted((a, b) => line(a) - line(b)),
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
