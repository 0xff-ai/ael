import type { HistoryGitProvenance, ProvenanceCommit } from '../ael/schema';

export interface ProvenanceRow {
  commit: ProvenanceCommit;
  /** `YYYY-MM-DD` from the commit's ISO date, independent of locale and zone. */
  date: string;
  /** Names the commit matched other than the current id (`check_drift`), comma-joined. */
  formerly?: string;
}

/** The moment an ISO date names. Dates keep their commit's UTC offset, so their text does not sort. */
function instantOf(date: string): number {
  const ms = Date.parse(date);
  return Number.isNaN(ms) ? Number.NEGATIVE_INFINITY : ms;
}

/**
 * Commits newest first by instant; ties keep the engine's order, and dates that do not parse (the
 * engine sends an empty one when Git has none) come last. `id` is the entity's current id.
 */
export function provenanceRows(
  git: Extract<HistoryGitProvenance, { status: 'history' }>,
  id: string,
): ProvenanceRow[] {
  return git.value
    .map((commit) => ({ commit, at: instantOf(commit.date) }))
    .sort((a, b) => (a.at < b.at ? 1 : a.at > b.at ? -1 : 0))
    .map(({ commit }) => {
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
  if (y === undefined || m === undefined || d === undefined) return date;
  const md = `${MONTHS[m - 1] ?? m} ${d}`;
  return y === thisYear ? md : `${md}, ${y}`;
}

interface HistorySummary {
  /** `8 changes`. */
  count: string;
  /** `latest Dec 6 by alice`; absent without commits. */
  latest?: string;
  /** How many commits of each event, in `EVENTS` order, events with none left out. */
  events: [ProvenanceEvent, number][];
}

/** The history in one line: how much, how recent, by whom. `rows` newest first. */
export function historySummary(rows: readonly ProvenanceRow[], thisYear: number): HistorySummary {
  const first = rows[0];
  const tally = new Map<ProvenanceEvent, number>();
  for (const r of rows) tally.set(r.commit.event, (tally.get(r.commit.event) ?? 0) + 1);
  return {
    count: rows.length === 1 ? '1 change' : `${rows.length} changes`,
    latest:
      first === undefined
        ? undefined
        : `latest ${shortDate(first.date, thisYear)} by ${first.commit.author}`,
    events: EVENTS.flatMap((e) => {
      const n = tally.get(e);
      return n === undefined ? [] : [[e, n] as [ProvenanceEvent, number]];
    }),
  };
}
