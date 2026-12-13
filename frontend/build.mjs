// Bundles src/main.ts into dist/app.js (one minified ES module), which the Rust binary embeds and serves as
// /assets/js/app.js (design §9, §10). A source map is written only with NODE_ENV=development; otherwise a stale
// one is removed so it never ends up embedded in a release build.
import { rm } from 'node:fs/promises';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const root = dirname(fileURLToPath(import.meta.url));
const development = process.env.NODE_ENV === 'development';
const outfile = join(root, 'dist', 'app.js');

await build({
  absWorkingDir: root,
  entryPoints: ['src/main.ts'],
  outfile,
  bundle: true,
  format: 'esm',
  platform: 'browser',
  target: 'es2022',
  minify: true,
  legalComments: 'none',
  sourcemap: development,
  logLevel: 'info',
});

if (!development) {
  await rm(`${outfile}.map`, { force: true });
}
