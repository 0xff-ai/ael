import { expect, it, vi } from 'vitest';
import { renderInWorkspace } from '../testing/render';
import { FileLink } from './FileLink';

it.each([
  ['an exact path with brackets', 'app/[id]/page.tsx', false, '/w/self/file/app/[id]/page.tsx'],
  ['a path with a space', 'app/my page.tsx', false, '/w/self/file/app/my%20page.tsx'],
  ['a pattern without wildcards', 'app/layout.tsx', true, '/w/self/file/app/layout.tsx'],
])('links %s to its file route', async (_, path, pattern, href) => {
  const view = await renderInWorkspace(<FileLink path={path} pattern={pattern} />, {
    links: 'workbench',
    onJump: () => {},
  });
  await expect.element(view.getByRole('link', { name: path })).toHaveAttribute('href', href);
});

it('opens Jump at the directory of a pattern with wildcards', async () => {
  const onJump = vi.fn();
  const view = await renderInWorkspace(<FileLink path="src/atoms/*.tsx" pattern />, {
    links: 'workbench',
    onJump,
  });
  await view.getByRole('button', { name: 'src/atoms/*.tsx' }).click();
  expect(onJump).toHaveBeenCalledExactlyOnceWith('/src/atoms');
});
