import * as hegel from '@hegeldev/hegel';
import * as gs from '@hegeldev/hegel/generators';
import { describe, expect, it } from 'vitest';
import type { LayoutBox, LayoutLink } from './elk';
import type { SystemLayout } from './systemLayout';
import { bestLayout, systemLayouts } from './systemLayout';
import { geometryProblems } from './testing';

const box = (key: string, members: LayoutBox[] = []): LayoutBox =>
  members.length === 0 ? { key, w: 120, h: 42, members } : { key, w: 160, h: 24, members };
const link = (src: string, dst: string): LayoutLink => ({ id: `${src} ${dst}`, src, dst });

/** Up to eight boxes nested at most three deep, and links between boxes that do not hold each other. */
function drawSystem(tc: hegel.TestCase): { boxes: LayoutBox[]; links: LayoutLink[] } {
  const index = (last: number) => tc.draw(gs.integers({ minValue: -1, maxValue: last }));
  const count = index(6) + 2;
  const parents: number[] = [];
  for (let i = 0; i < count; i++) {
    const parent = index(i - 1);
    parents.push((parents[parents[parent] ?? -1] ?? -1) === -1 ? parent : -1);
  }
  const holds = (holder: number, at: number): boolean =>
    at !== -1 && (at === holder || holds(holder, parents[at] ?? -1));
  const membersOf = (holder: number): LayoutBox[] =>
    parents.flatMap((parent, i) => (parent === holder ? [box(`box${i}`, membersOf(i))] : []));
  const links = Array.from({ length: index(9) + 1 }, () => [index(count - 1), index(count - 1)])
    .filter(([src = -1, dst = -1]) => src !== -1 && dst !== -1)
    .filter(([src = -1, dst = -1]) => !holds(src, dst) && !holds(dst, src))
    .map(([src, dst]) => link(`box${src}`, `box${dst}`));
  return {
    boxes: membersOf(-1),
    links: [...new Map(links.map((one) => [one.id, one])).values()],
  };
}

const geometryOf = ({ width, height, nodes, lines }: SystemLayout) => ({
  width,
  height,
  nodes,
  edges: Array.from(lines, ([id, points]) => ({ id, points })),
});
const nodeOf = ({ nodes }: SystemLayout, key: string) => {
  const node = nodes.find((placed) => placed.key === key);
  expect.assert(node !== undefined, `${key} is drawn`);
  return node;
};

describe('systemLayouts', () => {
  it('keeps every box clear of the others, in its container, and every line on its two boxes', () =>
    hegel.testAsync(
      async (tc) => {
        const { boxes, links } = drawSystem(tc);
        const problems = (await systemLayouts(boxes, links)).flatMap((layout) =>
          geometryProblems(geometryOf(layout), links),
        );
        expect(problems).toEqual([]);
      },
      { database: hegel.Database.disabled, seed: 42n, testCases: 40 },
    ));

  it('stands a box above the ones it uses', async () => {
    const boxes = ['a', 'b', 'c'].map((key) => box(key));
    for (const layout of await systemLayouts(boxes, [link('b', 'a'), link('a', 'c')])) {
      const tops = ['b', 'a', 'c'].map((key) => nodeOf(layout, key).box.y);
      expect(tops).toEqual(tops.toSorted((one, other) => one - other));
    }
  });

  it('runs no line around an open container for a cycle that its members do not close', async () => {
    // Two boxes outside use the container's members, which use one box outside.
    const boxes = [box('open', [box('one'), box('two')]), box('user'), box('used')];
    const links = [
      link('user', 'one'),
      link('one', 'two'),
      link('two', 'used'),
      link('used', 'one'),
    ];
    const best = bestLayout(await systemLayouts(boxes, links), { w: 1000, h: 800 });
    expect.assert(best !== undefined, 'a system has a layout');
    const frame = nodeOf(best, 'open').box;
    const around = [...best.lines].filter(
      ([, points]) =>
        points.some(({ y }) => y < frame.y) && points.some(({ y }) => y > frame.y + frame.h),
    );
    expect(around.length).toBeLessThanOrEqual(1);
    expect(nodeOf(best, 'one').box.y).toBeLessThan(nodeOf(best, 'two').box.y);
  });

  it('keeps the lines that enter an open container off its title', async () => {
    const members = ['a', 'b', 'c', 'd'];
    const boxes = [
      box('user'),
      box(
        'open',
        members.map((key) => box(key)),
      ),
    ];
    const links = members.map((key) => link('user', key));
    const best = bestLayout(await systemLayouts(boxes, links), { w: 1000, h: 800 });
    expect.assert(best !== undefined, 'a system has a layout');
    const { label } = nodeOf(best, 'open');
    expect.assert(label !== undefined, 'an open container has a title');
    const middle = label.y + label.h / 2;
    const entries = Array.from(best.lines.values(), (points) => {
      const inside = points.findIndex(({ y }) => y > middle);
      return points[inside]?.x;
    });
    expect(entries).toHaveLength(members.length);
    expect(entries.filter((x) => x !== undefined && x > label.x && x < label.x + label.w)).toEqual(
      [],
    );
  });

  it('lays out no boxes at all', async () => {
    expect(await systemLayouts([], [])).toEqual([]);
  });
});

describe('bestLayout', () => {
  const layout = (width: number, height: number, cost: number): SystemLayout => ({
    width,
    height,
    cost,
    nodes: [],
    lines: new Map(),
  });

  it('takes the plainest lines while both stand whole, and the larger names where one does not', () => {
    const wide = layout(1600, 400, 1);
    const tall = layout(500, 900, 3);
    expect(bestLayout([tall, wide], { w: 1600, h: 900 })).toBe(wide);
    expect(bestLayout([tall, wide], { w: 600, h: 900 })).toBe(tall);
    expect(bestLayout([], { w: 600, h: 900 })).toBeUndefined();
  });
});
