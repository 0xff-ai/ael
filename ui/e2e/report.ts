import type { Page } from '@playwright/test';
import type { GraphReport, StateSpec } from '../src/ael/schema.ts';

/** The spec of `state.<id>` as `ael serve` reports it, for expectations that follow the fixture. */
export async function stateSpec(page: Page, ws: string, id: string): Promise<StateSpec> {
  const graph: GraphReport = await (await page.request.get(`/api/w/${ws}/graph`)).json();
  const match = graph.matches.find(({ entity: { key } }) => key.kind === 'state' && key.id === id);
  if (match === undefined || !('State' in match.entity.body)) {
    throw new Error(`${ws} has no state.${id}`);
  }
  return match.entity.body.State;
}

/** The title of the entity `key` (`<kind>.<id>`) as `ael serve` reports it. */
export async function entityTitle(page: Page, ws: string, key: string): Promise<string> {
  const graph: GraphReport = await (await page.request.get(`/api/w/${ws}/graph`)).json();
  const match = graph.matches.find(({ entity }) => `${entity.key.kind}.${entity.key.id}` === key);
  if (match === undefined) {
    throw new Error(`${ws} has no ${key}`);
  }
  return match.entity.title;
}
