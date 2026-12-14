import { fixturePaths } from '../testing/live';

export * from './measurer';

/** Every workspace graph in fixtures (the five workspaces and every scenario with one). */
export const GRAPH_WORKSPACES: readonly string[] = fixturePaths
  .filter((p) => p.endsWith('/graph.json'))
  .map((p) => p.slice(0, -'/graph.json'.length));
