// What the grounding derives from an entity's engine data: incoming references grouped by the
// relation they arrive through, the decisions that affect it, and its code anchors.
import type { EntityKey } from '../ael/keys';
import { byKey, compareCodeUnits, keyOf } from '../ael/keys';
import type {
  AnchorPinKind,
  CodeRef,
  ContextEnvelope,
  CoreEdgeRel,
  Edge,
  VerifierRef,
} from '../ael/schema';
import { CORE_EDGE_RELS } from '../ael/schema';

/** A relation read from its target's side, as a heading over the sources: "called by", "owns". */
const PHRASE: Record<CoreEdgeRel, string> = {
  scope: 'in scope of',
  assumes: 'assumed by',
  parent: 'parent of',
  uses: 'used by',
  forbids: 'forbidden to',
  forbids_per: 'forbid basis for',
  implements: 'implemented by',
  satisfies: 'satisfied by',
  preserves: 'preserved by',
  derived_from: 'derived into',
  transitions: 'drives',
  owner: 'owns',
  exposed_on: 'exposes',
  calls: 'called by',
  reads: 'read by',
  writes: 'written by',
  sanitizes: 'sanitized by',
  triggered_by: 'triggers',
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
  const seen = new Map(edges.map((edge) => [keyOf(edge.src), edge.src]));
  return Array.from(seen.values()).sort(byKey);
};

/**
 * REFERENCED BY: incoming edges grouped per relation, core relations in ontology order, then
 * extension relations by name. `affects` is left out: those are the entity's decisions.
 */
export function referencedBy(incoming: Edge[]): RelationGroup[] {
  const byRel = Map.groupBy(
    incoming.filter((edge) => edge.rel !== 'affects'),
    (edge) => edge.rel,
  );
  return Array.from(byRel)
    .sort(([a], [b]) => relRank(a) - relRank(b) || compareCodeUnits(a, b))
    .map(([rel, edges]) => ({ rel, phrase: relationPhrase(rel), refs: distinctSources(edges) }));
}

/** The entity's decisions: those whose `affects` names it. */
export const affectedBy = (incoming: Edge[]): EntityKey[] =>
  distinctSources(incoming.filter((edge) => edge.rel === 'affects'));

/** A binding target as the engine prints it: the name or the path. */
export function refText(ref: CodeRef | VerifierRef): string {
  switch (ref.kind) {
    case 'symbol':
      return ref.name;
    case 'file':
      return ref.path;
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
  if (verifier.kind === 'file') {
    return verifier.path;
  }
  const own = keyOf(entity);
  return envelope?.resolved_anchors.find(
    (anchor) =>
      keyOf(anchor.entity) === own && anchor.kind === 'verifier' && anchor.anchor === verifier.name,
  )?.file;
}

export function codeAnchors(
  entity: EntityKey,
  code: readonly CodeRef[],
  envelope: ContextEnvelope | undefined,
): CodeAnchor[] {
  const own = keyOf(entity);
  const resolved =
    envelope?.resolved_anchors.filter(
      (anchor) => keyOf(anchor.entity) === own && anchor.kind === 'code',
    ) ?? [];
  const unresolved =
    envelope?.unresolved_anchors.filter(
      (anchor) => keyOf(anchor.entity) === own && anchor.kind === 'code',
    ) ?? [];
  const symbols = code.flatMap((ref) => (ref.kind === 'symbol' ? [refText(ref)] : []));
  return symbols.map((symbol): CodeAnchor => {
    const hit = resolved.find((anchor) => anchor.anchor === symbol);
    if (hit !== undefined) {
      return {
        state: hit.dirty ? 'dirty' : 'clean',
        symbol,
        file: hit.file,
        start: hit.start_line,
        end: hit.end_line,
        ...(hit.pinned !== undefined && { pinned: hit.pinned }),
      };
    }
    if (unresolved.some((anchor) => anchor.anchor === symbol)) {
      return { state: 'unresolved', symbol };
    }
    return { state: 'declared', symbol };
  });
}
