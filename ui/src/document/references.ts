// What the grounding derives from an entity's engine data: incoming references grouped by the
// relation they arrive through, the decisions that affect it, and its code anchors.
import { byKey, type EntityKey, keyOf } from '../ael/keys';
import {
  type AnchorPinKind,
  CORE_EDGE_RELS,
  type CodeRef,
  type ContextEnvelope,
  type CoreEdgeRel,
  type Edge,
  type VerifierRef,
} from '../ael/schema';

/** A relation read from its target's side, as a heading over the sources: "called by", "hosts". */
const PHRASE: Record<CoreEdgeRel, string> = {
  scope: 'in scope of',
  assumes: 'assumed by',
  parent: 'parent of',
  uses: 'used by',
  uses_part: 'part used by',
  forbids: 'forbidden to',
  forbids_per: 'forbid basis for',
  implements: 'implemented by',
  consumes: 'consumed by',
  satisfies: 'satisfied by',
  preserves: 'preserved by',
  derived_from: 'derived into',
  transitions: 'drives',
  component: 'hosts',
  interface: 'served by',
  calls: 'called by',
  reads: 'read by',
  writes: 'written by',
  sanitizes: 'sanitized by',
  trigger: 'triggers',
  watches: 'watched by',
  recovers: 'recovered by',
  steps: 'step of',
  motivated_by: 'motivates',
  affects: 'affected by',
  via: 'mediates',
  sides: 'traded off in',
};

const isCore = (rel: string): rel is CoreEdgeRel => Object.hasOwn(PHRASE, rel);

/** Core relations get a passive phrase; extension relations keep the engine's field name. */
export const relationPhrase = (rel: string): string =>
  isCore(rel) ? PHRASE[rel] : rel.replaceAll('_', ' ');

interface RelationGroup {
  rel: string;
  phrase: string;
  /** Distinct sources, in kind order then id. */
  refs: EntityKey[];
}

const relRank = (rel: string): number =>
  isCore(rel) ? CORE_EDGE_RELS.indexOf(rel) : CORE_EDGE_RELS.length;

const distinctSources = (edges: Edge[]): EntityKey[] => {
  const seen = new Map(edges.map((e) => [keyOf(e.src), e.src]));
  return [...seen.values()].sort(byKey);
};

/**
 * REFERENCED BY: incoming edges grouped per relation, core relations in ontology order, then
 * extension relations by name. `affects` is left out: those are the entity's decisions.
 */
export function referencedBy(incoming: Edge[]): RelationGroup[] {
  const byRel = Map.groupBy(
    incoming.filter((e) => e.rel !== 'affects'),
    (e) => e.rel,
  );
  return [...byRel]
    .sort(([a], [b]) => relRank(a) - relRank(b) || (a < b ? -1 : a > b ? 1 : 0))
    .map(([rel, edges]) => ({ rel, phrase: relationPhrase(rel), refs: distinctSources(edges) }));
}

/** The entity's decisions: those whose `affects` names it. */
export const affectedBy = (incoming: Edge[]): EntityKey[] =>
  distinctSources(incoming.filter((e) => e.rel === 'affects'));

/** A binding target as the engine prints it: the name, the path, the tag. */
export function refText(ref: CodeRef | VerifierRef): string {
  switch (ref.kind) {
    case 'symbol':
      return ref.name;
    case 'file':
      return ref.path;
    case 'label':
      return ref.tag;
    case 'glob':
      return ref.pattern;
    case 'package':
      return ref.name;
  }
}

/**
 * One symbol of an implementation binding's `code`. `declared` until a context envelope says
 * where it resolved; an envelope that does not mention the symbol leaves it declared.
 */
export type CodeAnchor =
  | { state: 'declared'; symbol: string }
  | {
      state: 'clean' | 'dirty';
      symbol: string;
      file: string;
      start: number;
      end: number;
      pinned?: AnchorPinKind;
    }
  | { state: 'unresolved'; symbol: string };

/** The file of a verifier: named by its binding, or where `entity`'s envelope resolved its symbol. */
export function verifierFile(
  entity: EntityKey,
  verifier: VerifierRef,
  envelope: ContextEnvelope | undefined,
): string | undefined {
  if (verifier.kind === 'file') return verifier.path;
  if (verifier.kind === 'label') return undefined;
  const own = keyOf(entity);
  return envelope?.resolved_anchors.find(
    (a) => keyOf(a.entity) === own && a.anchor === verifier.name && a.pinned !== 'signature',
  )?.file;
}

export function codeAnchors(
  entity: EntityKey,
  code: readonly CodeRef[],
  envelope: ContextEnvelope | undefined,
): CodeAnchor[] {
  const own = keyOf(entity);
  const resolved = envelope?.resolved_anchors.filter((a) => keyOf(a.entity) === own) ?? [];
  const unresolved = envelope?.unresolved_anchors.filter((a) => keyOf(a.entity) === own) ?? [];
  const symbols = code.flatMap((ref) => (ref.kind === 'symbol' ? [refText(ref)] : []));
  return symbols.map((symbol): CodeAnchor => {
    const hit = resolved.find((a) => a.anchor === symbol);
    if (hit !== undefined) {
      return {
        state: hit.dirty ? 'dirty' : 'clean',
        symbol,
        file: hit.file,
        start: hit.start_line,
        end: hit.end_line,
        ...(hit.pinned === undefined ? {} : { pinned: hit.pinned }),
      };
    }
    if (unresolved.some((a) => a.anchor === symbol)) return { state: 'unresolved', symbol };
    return { state: 'declared', symbol };
  });
}
