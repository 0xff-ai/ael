// The Explorer's rows: an order's sections as a tree whose nodes are groups (a facet, a kind, a
// file) or entities. In component order a component *is* its node: what it hosts (interfaces,
// states, operations) and its child components hang under it, and it never repeats as
// a row of its own. Pure, so every order on every workspace can be checked to place each entity
// exactly once, in the document's own sequence.
import type { EntityKind, Layer } from '../ael/keys';
import { keyOf } from '../ael/keys';
import type { ShowEntityDetail } from '../ael/schema';
import { kindLabel } from '../atoms';
import type { Section } from '../reading/order';

export type ExplorerNode = ExplorerGroup | ExplorerEntity;

interface ExplorerGroup {
  type: 'group';
  id: string;
  title: string;
  /** Top-level facet groups carry their facet colour swatch as a living legend. */
  layer?: Layer;
  /** A top-level group folds; a nested one is a section label over its rows. */
  nested: boolean;
  /** File order: the title is a path. */
  path: boolean;
  children: ExplorerNode[];
}

export interface ExplorerEntity {
  type: 'entity';
  /** The section id when the entity leads one (a component), else `e.<key>`. */
  id: string;
  key: string;
  detail: ShowEntityDetail;
  /** What a component hosts, then its child components; empty for every other entity. */
  children: ExplorerNode[];
}

const leaf = (detail: ShowEntityDetail): ExplorerEntity => {
  const key = keyOf(detail.entity.key);
  return { type: 'entity', id: `e.${key}`, key, detail, children: [] };
};

/** Groups consecutive same-kind child nodes under quiet non-folding kind headings. */
function groupByKind(parentId: string, nodes: ExplorerNode[]): ExplorerNode[] {
  const out: ExplorerNode[] = [];
  let runKind: EntityKind | undefined;
  let run: ExplorerNode[] = [];
  let runIndex = 0;
  const flush = () => {
    if (runKind === undefined || run.length === 0) {
      return;
    }
    out.push({
      type: 'group',
      id: `${parentId}.kind.${runKind}.${runIndex++}`,
      title: kindLabel(runKind, run.length),
      layer: undefined,
      nested: true,
      path: false,
      children: run,
    });
    run = [];
    runKind = undefined;
  };
  for (const node of nodes) {
    if (node.type !== 'entity') {
      flush();
      out.push(node);
      continue;
    }
    const kind = node.detail.entity.key.kind;
    if (kind !== runKind) {
      flush();
      runKind = kind;
    }
    run.push(node);
  }
  flush();
  return out;
}

function fromSection(section: Section, nested: boolean): ExplorerNode {
  const rawChildren = [
    ...section.items.map(leaf),
    ...section.sections.map((sub) => fromSection(sub, true)),
  ];
  if (section.lead !== undefined) {
    const children = rawChildren.length > 0 ? groupByKind(section.id, rawChildren) : rawChildren;
    return {
      type: 'entity',
      id: section.id,
      key: keyOf(section.lead.entity.key),
      detail: section.lead,
      children,
    };
  }
  return {
    type: 'group',
    id: section.id,
    title: section.title,
    layer: nested ? undefined : section.layer,
    nested,
    path: section.file !== undefined && section.file !== null,
    children: rawChildren,
  };
}

export function explorerTree(sections: readonly Section[]): ExplorerNode[] {
  return sections.map((section) => fromSection(section, false));
}

/** Every entity key in row order (a node before its children). */
export function explorerKeys(nodes: readonly ExplorerNode[]): string[] {
  return nodes.flatMap((node) => [
    ...(node.type === 'entity' ? [node.key] : []),
    ...explorerKeys(node.children),
  ]);
}

/**
 * Ids of the nodes that fold and must be open for `key`'s row to show: its foldable ancestors
 * and, when it has rows of its own (a component), itself. Empty when no node holds `key`.
 */
export function openFor(nodes: readonly ExplorerNode[], key: string): string[] {
  for (const node of nodes) {
    const folds = node.type === 'entity' || !node.nested;
    if (node.type === 'entity' && node.key === key) {
      return node.children.length > 0 ? [node.id] : [];
    }
    const inner = openFor(node.children, key);
    if (inner.length > 0 || holds(node.children, key)) {
      return folds ? [node.id, ...inner] : inner;
    }
  }
  return [];
}

const holds = (nodes: readonly ExplorerNode[], key: string): boolean =>
  nodes.some((node) => (node.type === 'entity' && node.key === key) || holds(node.children, key));
