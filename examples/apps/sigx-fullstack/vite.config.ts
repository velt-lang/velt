import { defineConfig } from 'vite';
import sigx from '@sigx/vite';
import { sigxServer } from '@sigx/vite/server';

// The browser build (dist/client), and for the Node comparison the same server handler built
// for Node (dist/node, `vite build --ssr src/server/app.ts`). The Velt server compiles the
// sources itself.
export default defineConfig({
    plugins: [sigx(), sigxServer()],
    oxc: { jsx: { runtime: 'automatic', importSource: 'sigx' } },
    build: { outDir: 'dist/client' },
});
