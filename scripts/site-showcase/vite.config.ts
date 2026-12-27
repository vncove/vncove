// Serves the browser build with the website's sample library, for retaking
// site/*.webp. Run: npx vite --config scripts/site-showcase/vite.config.ts
import { fileURLToPath } from 'node:url';
import { defineConfig, mergeConfig, type Plugin } from 'vite';
import base from '../../vite.config';

const root = fileURLToPath(new URL('../..', import.meta.url));
const mock = fileURLToPath(new URL('../../src/data/mockData.ts', import.meta.url));
const showcase = fileURLToPath(new URL('./showcaseData.ts', import.meta.url));

function useShowcaseData(): Plugin {
  return {
    name: 'vncove-showcase-data',
    enforce: 'pre',
    async resolveId(source, importer, options) {
      if (!importer || importer === showcase) return null;
      const resolved = await this.resolve(source, importer, { ...options, skipSelf: true });
      return resolved?.id === mock ? showcase : null;
    },
  };
}

export default defineConfig(async (env) =>
  mergeConfig(await (typeof base === 'function' ? base(env) : base), {
    root,
    plugins: [useShowcaseData()],
  }),
);
