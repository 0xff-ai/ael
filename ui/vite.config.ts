/// <reference types="vitest/config" />
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { playwright } from '@vitest/browser-playwright';
import type { Plugin } from 'vite';
import { defineConfig } from 'vite';
import {
  BROWSER_TESTS,
  LIVE_TESTS,
  UNIT_TEST_CONFIG,
  WASI_TESTS,
} from './scripts/vitestProjects.ts';

// Extra allowed hosts for dev/preview (for example, `VITE_ALLOWED_HOSTS=.ts.net`).
const allowedHosts = (process.env.VITE_ALLOWED_HOSTS ?? '')
  .split(',')
  .map((host) => host.trim())
  .filter(Boolean);
const apiTarget = process.env.AEL_API_URL ?? 'http://127.0.0.1:5274';
const proxy = { '/api': { target: apiTarget, changeOrigin: true } };
const base = process.env.VITE_BASE_PATH ?? '/';
const staticDemo = ['1', 'true'].includes(process.env.VITE_STATIC_DEMO ?? '');

function pagesFallback(): Plugin {
  const site = `${base.replace(/\/+$/, '')}/`;
  const routes = /^w\//;
  const routeParam = '__ael_route';
  return {
    name: 'ael-pages-fallback',
    transformIndexHtml: {
      order: 'pre',
      handler: () => [
        {
          tag: 'script',
          injectTo: 'head-prepend',
          children: `{
            const route = new URLSearchParams(location.search).get(${JSON.stringify(routeParam)});
            if (route && ${routes}.test(route)) {
              const next = new URL(${JSON.stringify(site)} + route, location.origin);
              if (next.pathname.startsWith(${JSON.stringify(site)})) history.replaceState(null, '', next);
            }
          }`,
        },
      ],
    },
    async writeBundle({ dir }) {
      if (dir === undefined) {
        throw new Error('Pages build requires an output directory');
      }
      await writeFile(
        join(dir, '404.html'),
        `<!doctype html>
<html lang="en"><meta charset="utf-8"><title>AEL Workbench</title>
<script>
const site = ${JSON.stringify(site)};
const route = location.pathname.slice(site.length);
if (location.pathname.startsWith(site) && ${routes}.test(route)) {
  location.replace(site + '?' + new URLSearchParams({
    ${routeParam}: route + location.search + location.hash
  }));
}
</script>
<a href="${site}">Open the AEL Workbench</a>
</html>\n`,
      );
    },
    configurePreviewServer(server) {
      // Exercise the same redirect for dotted entity keys that Vite's fallback treats as files.
      server.middlewares.use((request, _response, next) => {
        const path = request.url ?? '';
        if (
          request.method === 'GET' &&
          request.headers.accept?.includes('text/html') &&
          path.startsWith(site) &&
          routes.test(path.slice(site.length))
        ) {
          request.url = `${site}404.html`;
        }
        next();
      });
    },
  };
}

export default defineConfig({
  base,
  // Scripts and styles name other assets relative to themselves, so that `ael export` can put the
  // same build under any path. Only index.html, which every route serves, names them from `base`.
  experimental: {
    renderBuiltUrl: (_file, { hostType }) => (hostType === 'html' ? undefined : { relative: true }),
  },
  publicDir: staticDemo ? 'public' : false,
  plugins: [
    react({ compiler: { reportDiagnostics: true } }),
    tailwindcss(),
    staticDemo && pagesFallback(),
  ],
  // Prebundled, libavoid would look for its WebAssembly file beside the dev server's bundle.
  optimizeDeps: { exclude: ['libavoid-js'] },
  build: {
    // The Workbench ships these packages, and their licenses ask for their text to go along.
    license: { fileName: 'licenses.md' },
    rolldownOptions: {
      // React Compiler leaves a component it cannot compile unmemoized and only warns, so the build
      // fails instead. A component opts out with a `'use no memo'` directive. The compiler reports
      // TanStack Virtual in `SourceViewer.tsx` as incompatible even then, so only that notice passes.
      onwarn(warning, warn) {
        if (warning.plugin !== 'vite:react-compiler') {
          warn(warning);
          return;
        }
        const source = (warning.id ?? warning.loc?.file ?? warning.message).replaceAll('\\', '/');
        if (
          !(
            warning.message.includes('react-compiler(IncompatibleLibrary)') &&
            source.endsWith('src/document/SourceViewer.tsx')
          )
        ) {
          throw new Error(warning.message);
        }
      },
    },
  },
  server: { allowedHosts, proxy: staticDemo ? undefined : proxy },
  preview: { allowedHosts, proxy: staticDemo ? undefined : proxy },
  test: {
    environment: 'node',
    hookTimeout: 60_000,
    testTimeout: 30_000,
    projects: [
      { extends: true, test: { name: 'unit', ...UNIT_TEST_CONFIG } },
      {
        extends: true,
        test: {
          name: 'live',
          include: [...LIVE_TESTS],
          globalSetup: ['./src/testing/globalSetup.ts'],
        },
      },
      { extends: true, test: { name: 'wasi', include: [...WASI_TESTS] } },
      {
        extends: true,
        // Found only once a test imports it, which would reload the page under the test.
        optimizeDeps: { include: ['@base-ui/react/toggle'] },
        test: {
          name: 'browser',
          include: [...BROWSER_TESTS],
          // A failing `expect.element` retries for this long.
          testTimeout: 10_000,
          browser: {
            enabled: true,
            headless: true,
            screenshotFailures: false,
            provider: playwright(),
            instances: [{ browser: 'chromium' }],
          },
        },
      },
    ],
  },
});
