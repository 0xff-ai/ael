import type { HistoryGitProvenance, ProvenanceCommit } from '../ael/schema';

export interface ProvenanceRow {
  commit: ProvenanceCommit;
  /** `YYYY-MM-DD` from the commit's ISO date, independent of locale and zone. */
  date: string;
  /** Names the commit matched other than the current id (`check_drift`), comma-joined. */
  formerly?: string;
}

/** Commits in the engine's newest-first order; `id` is the entity's current id. */
export function provenanceRows(
  git: Extract<HistoryGitProvenance, { status: 'history' }>,
  id: string,
): ProvenanceRow[] {
  return git.value.map((commit) => {
    const other = (commit.matched_names ?? []).filter((n) => n !== id);
    return {
      commit,
      date: commit.date.slice(0, 10),
      formerly: other.length === 0 ? undefined : other.join(', '),
    };
  });
}

export type ProvenanceEvent = ProvenanceCommit['event'];

/** Events in the order an entity lives them, for the legend and its filters. */
const EVENTS: readonly ProvenanceEvent[] = ['introduced', 'renamed', 'amended', 'referenced'];

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

/**
 * `Dec 6` from `2026-12-06`, with the year only when it is not `thisYear`. Read from the string,
 * so it never shifts with the reader's zone or locale.
 */
export function shortDate(date: string, thisYear: number): string {
  const [y, m, d] = date.split('-').map(Number);
  if (y === undefined || m === undefined || d === undefined) {
    return date;
  }
  const md = `${MONTHS[m - 1] ?? m} ${d}`;
  return y === thisYear ? md : `${md}, ${y}`;
}

interface HistorySummary {
  /** The newest commit's date and author, each absent when Git has none; absent without commits. */
  latest?: { date?: string; author?: string };
  /** How many commits of each event, in `EVENTS` order, events with none left out. */
  events: [ProvenanceEvent, number][];
}

/** What the folded history says: how recent, by whom, which events. `rows` newest first. */
export function historySummary(rows: readonly ProvenanceRow[]): HistorySummary {
  const first = rows[0];
  const tally = new Map<ProvenanceEvent, number>();
  for (const r of rows) {
    tally.set(r.commit.event, (tally.get(r.commit.event) ?? 0) + 1);
  }
  return {
    latest: first && {
      date: first.date === '' ? undefined : first.date,
      author: first.commit.author === '' ? undefined : first.commit.author,
    },
    events: EVENTS.flatMap((e) => {
      const n = tally.get(e);
      return n === undefined ? [] : [[e, n] as [ProvenanceEvent, number]];
    }),
  };
}
