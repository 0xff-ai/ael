// What the relation line under a document item says, independent of how it is drawn: the
// CONTENT axis of the chip options. A style (RelationChips.tsx) renders any content.
import type { Graph } from '../ael/graph';
import { type EntityKind, keyOf, type Layer, layerOf } from '../ael/keys';
import type { Diagnostic, Severity, ShowEntityDetail } from '../ael/schema';
import { type Title, titleOf } from '../ael/title';
import { isForbidRel } from '../atoms/Forbid';
import { kindPlural } from './order';
import { type RelGroup, relationGroups, ruleWords } from './relations';

export const CONTENTS = ['kind', 'verb', 'names', 'split', 'why'] as const;
type ChipContent = (typeof CONTENTS)[number];

export interface Chip {
  /** What the inspector lands on: a group id (`out.reads`), `kind.<kind>`, `all` or `health`. */
  target: string;
  /** The accessible name: the relation in words. */
  label: string;
  /** Colour of the chip; absent for the neutral fold and state chips. */
  layer?: Layer;
  icon?: EntityKind;
  verb?: string;
  names?: Title[];
  /**
   * Which way the chip's relations run: `out` when this entity refers to the others, `in` when
   * they refer to it, `both` when some run each way. Absent on a chip not about relations.
   */
  dir?: ChipDir;
  /** State chips: the worst severity among the entity's findings. */
  tone?: Severity;
  /** State chips: what the findings are about. */
  text?: string;
  /** A forbidden boundary: drawn with the forbid mark in place of the kind icon. */
  forbid?: boolean;
}

type ChipDir = 'out' | 'in' | 'both';

interface ChipRun {
  /** Split content: which side of the entity the run's relations are on. */
  dir?: 'out' | 'in';
  chips: Chip[];
}

export interface ChipLine {
  runs: ChipRun[];
}

const NAMES_SHOWN = 2;

const list = (titles: readonly string[]): string =>
  titles.length <= 1
    ? (titles[0] ?? '')
    : `${titles.slice(0, -1).join(', ')} and ${titles.at(-1) ?? ''}`;

function verbChip(subject: string, g: RelGroup, graph: Graph, named: boolean): Chip {
  const titles = g.refs.map((k) => {
    const d = graph.get(k);
    return d === undefined ? { text: k.id, mono: true } : titleOf(d.entity);
  });
  const first = g.refs[0];
  const shown = titles.length <= NAMES_SHOWN ? titles : titles.slice(0, 1);
  return {
    target: g.id,
    label: `${subject} ${g.verb} ${list(titles.map((t) => t.text))}`,
    layer: first === undefined ? undefined : layerOf(first.kind),
    icon: first?.kind,
    verb: g.verb,
    dir: g.dir,
    ...(isForbidRel(g.rel) ? { forbid: true } : {}),
    ...(named ? { names: shown } : {}),
  };
}

/** The one direction every group runs in, or `both`. */
function sideOf(groups: readonly RelGroup[]): ChipDir {
  const [first, ...more] = new Set(groups.map((g) => g.dir));
  return first !== undefined && more.length === 0 ? first : 'both';
}

function kindChips(subject: string, groups: readonly RelGroup[], graph: Graph): Chip[] {
  const related = new Map(groups.flatMap((g) => g.refs.map((k) => [keyOf(k), k])));
  const byKind = Map.groupBy(related.values(), (k) => k.kind);
  return [...byKind].map(([kind, keys]) => {
    const titles = keys.map((k) => {
      const d = graph.get(k);
      return d === undefined ? k.id : titleOf(d.entity).text;
    });
    const noun = keys.length === 1 ? kind : kindPlural(kind).toLowerCase();
    return {
      target: `kind.${kind}`,
      label: `${subject} relates to ${noun}: ${list(titles)}`,
      layer: layerOf(kind),
      icon: kind,
      dir: sideOf(groups.filter((g) => g.refs.some((k) => k.kind === kind))),
    };
  });
}

function stateChip(findings: readonly Diagnostic[]): Chip | undefined {
  if (findings.length === 0) return undefined;
  const error = findings.some((f) => f.severity === 'error');
  const rules = [...new Set(findings.map((f) => ruleWords(f.rule)))];
  return {
    target: 'health',
    label: `${error ? 'errors' : 'warnings'}: ${rules.join(', ')}`,
    tone: error ? 'error' : 'warning',
    text: rules.length === 1 ? (rules[0] ?? '') : 'rules',
  };
}

/** The relation line of `detail` under `content`, with its state chip (if any) first. */
export function chipLine(
  content: ChipContent,
  detail: ShowEntityDetail,
  graph: Graph,
  findings: readonly Diagnostic[],
  /** Only these relation groups (by id); default all. */
  only?: ReadonlySet<string>,
): ChipLine {
  const subject = titleOf(detail.entity).text;
  const groups = relationGroups(detail).filter((g) => only === undefined || only.has(g.id));
  const state = stateChip(findings);
  const runs: ChipRun[] = state === undefined ? [] : [{ chips: [state] }];
  switch (content) {
    case 'kind':
      runs.push({ chips: kindChips(subject, groups, graph) });
      break;
    case 'verb':
    case 'names':
      runs.push({ chips: groups.map((g) => verbChip(subject, g, graph, content === 'names')) });
      break;
    case 'split':
      for (const dir of ['out', 'in'] as const) {
        const side = groups.filter((g) => g.dir === dir);
        if (side.length > 0) {
          runs.push({ dir, chips: side.map((g) => verbChip(subject, g, graph, false)) });
        }
      }
      break;
    case 'why': {
      const rest = groups.filter((g) => !g.why);
      const chips = groups.filter((g) => g.why).map((g) => verbChip(subject, g, graph, true));
      if (rest.length > 0) {
        chips.push({ target: 'all', label: `more relations of ${subject}`, dir: sideOf(rest) });
      }
      runs.push({ chips });
      break;
    }
  }
  return { runs: runs.filter((r) => r.chips.length > 0) };
}
