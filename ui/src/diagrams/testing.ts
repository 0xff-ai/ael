import { fixtureGraph, fixturePaths } from '../testing/live';

export * from './measurer';

/** What a drawing reads of a workspace's graph: keys, titles, bodies, edges and tradeoffs, no locations. */
const drawnFacts = (ws: string): string =>
  JSON.stringify(
    fixtureGraph(ws).all.map((detail) => [
      detail.entity.key,
      detail.entity.title,
      detail.entity.body,
      detail.outgoing,
      detail.incoming,
      detail.tradeoffs,
    ]),
  );

/**
 * The workspaces and scenarios with distinct graphs, one per graph. Most scenarios edit code, pins
 * or waivers and leave the graph of the workspace they copy unchanged.
 */
export const GRAPH_WORKSPACES: readonly string[] = [
  ...Map.groupBy(
    fixturePaths
      .filter((p) => p.endsWith('/graph.json'))
      .map((p) => p.slice(0, -'/graph.json'.length)),
    drawnFacts,
  ).values(),
].flatMap((same) => same.slice(0, 1));
