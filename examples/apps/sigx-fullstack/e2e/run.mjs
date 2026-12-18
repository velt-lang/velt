// The example's end-to-end test, in one command (after `pnpm install`):
//
//   node e2e/run.mjs                 build the client, start the Velt server, run every check
//   node e2e/run.mjs --node          the same checks against the Node server (sigx's own SSR)
//   node e2e/run.mjs --compare       both servers: the checks, then their HTML diffed
//   node e2e/run.mjs --dev           under `velt dev`: the checks, then hot-reload edits
//   --api-only                       with the above: the sigx-free server (server/api-only.velt),
//                                    JSON API checks only (what builds on Velt today)
//
// Needs Node 22+, pnpm's node_modules, Chromium through Playwright (`npx playwright install
// chromium`, or a global `playwright`), and `velt` on PATH (or VELT=<path to velt>). Exits 1 if
// a check fails. Builds go to dist/ and target/, which are ignored.
import { spawn, execFileSync } from 'node:child_process';
import { cp, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { run } from './checks.mjs';
import { diffDocuments } from './compare.mjs';
import { apiHotReload, hotReload } from './hot-reload.mjs';

const APP = join(dirname(fileURLToPath(import.meta.url)), '..');
const VELT = process.env.VELT ?? 'velt';
const args = new Set(process.argv.slice(2));
const apiOnly = args.has('--api-only');
const ENTRY = apiOnly ? 'server/api-only.velt' : 'server/main.velt';
const CHECK_NAMES = apiOnly ? ['jsonApi'] : undefined;

async function loadChromium() {
    try {
        return (await import('playwright')).chromium;
    } catch {
        // A global install (npm i -g playwright).
        const root = execFileSync('npm', ['root', '-g'], { encoding: 'utf8' }).trim();
        return createRequire(join(root, 'noop.js'))('playwright').chromium;
    }
}

function sh(cmd, argv, cwd = APP) {
    execFileSync(cmd, argv, { cwd, stdio: ['ignore', 'inherit', 'inherit'] });
}

/** Starts a server process and resolves once it prints its `listening on <url>` line. */
function start(name, cmd, argv, { cwd = APP, env = {}, timeoutMs = 600_000 } = {}) {
    const child = spawn(cmd, argv, { cwd, env: { ...process.env, ...env }, detached: true });
    let out = '';
    const url = new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error(`${name}: no "listening" line in ${timeoutMs} ms\n${out}`)), timeoutMs);
        const onData = (d) => {
            out += d;
            const m = /listening on (http:\/\/[^\s]+)/.exec(out);
            if (m) {
                clearTimeout(timer);
                resolve(m[1]);
            }
        };
        child.stdout.on('data', onData);
        child.stderr.on('data', onData);
        child.on('exit', (code) => {
            clearTimeout(timer);
            reject(new Error(`${name} exited (${code}) before listening\n${out}`));
        });
    });
    return {
        url,
        output: () => out,
        stop() {
            // The whole process group: `velt dev` runs the program as a child of its own.
            try { process.kill(-child.pid, 'SIGTERM'); } catch { /* already gone */ }
        },
    };
}

const PORTS = { velt: '3100', node: '3101', dev: '3102' };

async function startVelt() {
    sh(VELT, ['build', '--release', '-o', 'target/bin/server', ENTRY]);
    return start('velt', join(APP, 'target/bin/server'), [], { env: { PORT: PORTS.velt } });
}

async function startNode() {
    sh('pnpm', ['exec', 'vite', 'build', '--ssr', 'src/server/app.ts', '--outDir', 'dist/node', '--logLevel', 'warn']);
    return start('node', process.execPath, ['node/server.mjs', PORTS.node]);
}

/** A copy of the app to edit under `velt dev`, sharing node_modules and the client build. */
async function devCopy() {
    const dir = await mkdtemp(join(tmpdir(), 'sigx-fullstack-'));
    for (const f of ['package.json', 'package.velt', 'src', 'server']) await cp(join(APP, f), join(dir, f), { recursive: true });
    const lock = join(APP, 'velt.lock.json');
    await cp(lock, join(dir, 'velt.lock.json')).catch(() => {});
    // The http-server dependency is a path relative to the repository.
    const pkg = (await readFile(join(dir, 'package.velt'), 'utf8')).replace(
        '../../../packages/http-server',
        join(APP, '../../../packages/http-server'),
    );
    await writeFile(join(dir, 'package.velt'), pkg);
    await symlink(join(APP, 'node_modules'), join(dir, 'node_modules'));
    await symlink(join(APP, 'dist'), join(dir, 'dist'));
    return dir;
}

async function main() {
    const chromium = await loadChromium();
    sh('pnpm', ['exec', 'vite', 'build', '--logLevel', 'warn']);
    const servers = [];
    let failed = 0;
    try {
        if (args.has('--dev')) {
            const dir = await devCopy();
            const dev = start('velt dev', VELT, ['dev', ENTRY], { cwd: dir, env: { PORT: PORTS.dev } });
            servers.push(dev);
            const base = await dev.url;
            console.log(`# velt dev at ${base}`);
            failed += await run(base, chromium, CHECK_NAMES);
            failed += apiOnly ? await apiHotReload(base, dir, dev) : await hotReload(base, dir, dev, chromium);
            await rm(dir, { recursive: true, force: true });
        } else {
            const want = args.has('--compare') ? ['velt', 'node'] : args.has('--node') ? ['node'] : ['velt'];
            const bases = {};
            for (const name of want) {
                const server = name === 'velt' ? await startVelt() : await startNode();
                servers.push(server);
                bases[name] = await server.url;
            }
            // Before the checks change the catalog: both servers start from the same data.
            if (args.has('--compare') && !apiOnly) failed += await diffDocuments(bases.velt, bases.node);
            for (const name of want) {
                console.log(`# ${name} at ${bases[name]}`);
                failed += await run(bases[name], chromium, name === 'velt' ? CHECK_NAMES : undefined);
            }
        }
    } finally {
        for (const s of servers) s.stop();
    }
    console.log(failed === 0 ? 'all checks passed' : `${failed} check(s) failed`);
    process.exit(failed === 0 ? 0 : 1);
}

await main();
