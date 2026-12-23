/**
 * Differential test of sigx's SSR writers (src/server/writers.ts) with and without component-hook
 * plugins. Every case renders, under each plugin configuration, through sigx's walk (writers off),
 * through the writers, and through the mixed writers (Row without a writer, every other Level
 * through sigx), in one binary: the three must be the same bytes. Under `node` only the walk runs
 * (Node builds have no writers), and its per-case hashes must equal the Velt walk's.
 *
 * Configurations: 0 no plugins; 1 islands + resume (with their `claims`); 2 islands + resume with
 * the claims removed (their hooks run around writers); 3 a plugin with all three component hooks
 * that claims nothing (declared: never called for a written component).
 *
 * difftest <cases> <seed> <velt|node> [noslot] [from=<i>] [to=<i>]: the cases are the four benchmark scenarios, then
 * `cases` seeded random trees mixing the components with writers (Card, Row, Table, Level) with
 * components without (Box, Label, Pair, Slotted), a resumable component stamped `__resumeId`
 * (Counter, whose writer writes WRITER: it must never run), `client:*` call sites on written
 * components, host elements with attributes to escape, adjacent text, null/true/false children,
 * numbers, keyed arrays, conditionals and named-slot children. Prints
 * `case <i> <config> <fnv1a of the walk's HTML> <bytes>` per case and configuration, then
 * `mismatches <n>` and the hook calls of configuration 3.
 */
import { createSSR } from '../../packages/server-renderer/src/ssr.ts';
import type { SSRPlugin } from '../../packages/server-renderer/src/plugin.ts';
import { packsWithClaims, packsUndeclared } from './packs.ts';
// The client:* attributes on JSX (types; the islands pack reads them).
import '../../packages/ssr-islands/src/client-directives.ts';
import { component, useData, useStream, type JSXElement } from 'sigx';
import { buildJsx, Card, Row, Table, Level } from '../../benchmarks/src/scenarios/build-jsx.tsx';
import type { TableRow } from '../../benchmarks/src/scenarios/data.ts';
import { ssrWriter, removeSsrWriter, type SsrWriter } from '../../packages/server-renderer/src/server/writers.ts';
import { installWriters, removeWriters } from './writers.ts';

// --- components without a writer ------------------------------------------------

const Box = component<{ tone: string }>((ctx) => {
    const { slots } = ctx;
    return () => <div class={'box ' + ctx.props.tone}>{slots.default?.()}</div>;
});

const Label = component<{ text: string }>((ctx) => {
    return () => <span title={ctx.props.text}>{ctx.props.text}</span>;
});

/** Two adjacent texts: the walk separates them with `<!--t-->`. */
const Pair = component<{ a: string; b: string }>((ctx) => {
    return () => <>{ctx.props.a}{ctx.props.b}</>;
});

/** Named slots. */
const Slotted = component<{ n: number }>((ctx) => {
    const { slots } = ctx;
    const named: any = slots;
    return () => <section>{named.head?.()}<i>{ctx.props.n}</i>{slots.default?.()}</section>;
});

/** A resumable component by its stamp (its signal has no key: velt-lang/velt#936 for the keyed call). */
const Counter = component<{ initial: number }>((ctx) => {
    const count = ((init: number) => ctx.signal(init))(ctx.props.initial);
    return () => <button {...({ 'data-sigx-b': (ctx as any).$sigxB } as any)}>count: {count.value}</button>;
}, { name: 'Counter' });
Counter.__resumeId = 'Counter';
Counter.__resumeMode = 'resume';

/** Counter's writer, attached under configuration 1 only: resume claims every Counter there, so it must never run. */
function counterW(_p: Record<string, any>, wa: any): boolean {
    const w = wa as SsrWriter;
    w.write('WRITER');
    return true;
}

/** Data pages: `useData` (static and getter keys, a shared key, `server: false`) and `useStream`. */
const User = component<{ id: number }>((ctx) => {
    const user = useData('user:' + ctx.props.id, async () => ({ name: 'n<' + ctx.props.id + '>', tags: ['a&b', 'c'] }));
    return () => <p class="user">{user.match({ pending: () => 'loading', ready: (u) => <b title={u.name}>{u.name}{u.tags.join(' ')}</b> })}</p>;
}, { name: 'User' });
const Late = component<{ q: string }>((ctx) => {
    // A static key: a getter key does not compile on Velt here yet.
    const q = ctx.props.q;
    const r = useData('late:' + q, async (key) => { await new Promise<void>((done) => setTimeout(done, 1)); return key + '!'; });
    const off = useData('client:' + ctx.props.q, async () => 'never', { server: false });
    return () => <i>{r.match({ pending: () => 'loading', ready: (v) => v })}|{off.match({ pending: () => 'client only', ready: (v) => v })}</i>;
}, { name: 'Late' });
async function* tokens(n: number): AsyncGenerator<string> {
    for (let i = 0; i < n; i++) yield 't' + i + '&';
}
const Stream = component<{ name: string; n: number }>((ctx) => {
    const text = useStream('stream:' + ctx.props.name, () => tokens(ctx.props.n));
    return () => <pre>{text.value}</pre>;
}, { name: 'Stream' });

function dataPage(second: boolean): JSXElement {
    if (second) return <main><Box tone="t"><User id={7} /><Stream name="b" n={0} /></Box><Late q="z" client:load /><Counter initial={2} /></main>;
    return <main><User id={1} /><User id={1} /><User id={2} /><Late q="x" /><Stream name="a" n={3} /><Card title="after">x</Card></main>;
}

// --- the generator ------------------------------------------------------------------

/** A deterministic generator (an LCG on numbers that stay exact in a double). */
class Rand {
    s: number;
    /** No named-slot children. */
    noSlot: boolean = false;
    constructor(seed: number) { this.s = seed % 2147483647; if (this.s <= 0) this.s += 2147483646; }
    next(): number { this.s = (this.s * 16807) % 2147483647; return this.s; }
    int(n: number): number { return this.next() % n; }
    pick(xs: string[]): string { return xs[this.int(xs.length)]; }
}

const TEXTS: string[] = ['', 'a', 'plain text', 'A & B', '<b>not a tag</b>', '"quoted"', "it's", 'é ü — ©', '0', ' ', '&amp;'];
const TAGS: string[] = ['div', 'p', 'span', 'ul', 'li', 'em', 'td'];

function rows(r: Rand): TableRow[] {
    const out: TableRow[] = [];
    const n = r.int(4);
    for (let i = 0; i < n; i++) {
        out.push({
            id: r.int(1000),
            name: r.pick(TEXTS),
            email: r.pick(TEXTS) + '@x.org',
            role: r.pick(['admin', 'editor', 'a<b']),
            score: r.int(10000) / 100,
            active: r.int(2) === 0,
        });
    }
    return out;
}

function kids(r: Rand, depth: number): JSXElement[] {
    const out: JSXElement[] = [];
    const n = r.int(4);
    for (let i = 0; i < n; i++) out.push(node(r, depth + 1));
    return out;
}

function node(r: Rand, depth: number): JSXElement {
    let k = depth >= 4 ? r.int(4) : r.int(19);
    if (r.noSlot && (k === 6 || k === 12)) k = 5;
    switch (k) {
        case 0: return r.pick(TEXTS);
        case 1: return r.int(100) - 50;
        case 2: return r.int(3) === 0 ? null : (r.int(2) === 0);
        case 3: return <Label text={r.pick(TEXTS)} />;
        case 4: {
            const tag = r.pick(TAGS);
            const cls = r.pick(TEXTS);
            const children = kids(r, depth);
            switch (tag) {
                case 'div': return <div class={cls}>{children}</div>;
                case 'p': return <p id={'p' + r.int(9)}>{children}</p>;
                case 'span': return <span>{children}</span>;
                case 'ul': return <ul>{children.map((c, i) => <li key={String(i)}>{c}</li>)}</ul>;
                case 'em': return <em title={cls}>{children}</em>;
                default: return <b>{children}</b>;
            }
        }
        case 5: return <Card title={r.pick(TEXTS)}>{kids(r, depth)}</Card>;
        case 6: return <Card title={r.pick(TEXTS)}><p slot="extra">named</p>{kids(r, depth)}</Card>;
        case 7: return <Table rows={rows(r)} />;
        case 8: { const row = rows(r); return row.length > 0 ? <Row row={row[0]} /> : null; }
        case 9: return <Level depth={1 + r.int(3)} branching={1 + r.int(3)} />;
        case 10: return <Box tone={r.pick(TEXTS)}>{kids(r, depth)}</Box>;
        case 11: return <Pair a={r.pick(TEXTS)} b={r.pick(TEXTS)} />;
        case 12: return <Slotted n={r.int(9)}><b slot="head">{r.pick(TEXTS)}</b>{kids(r, depth)}</Slotted>;
        case 13: return r.int(2) === 0 ? <Card title="cond">{kids(r, depth)}</Card> : null;
        case 14: return <>{kids(r, depth)}</>;
        // Islands and resume: a resumable component, and client:* call sites of written components.
        case 15: return <Counter initial={r.int(50)} />;
        case 16: return <Card title={r.pick(TEXTS)} client:visible>{kids(r, depth)}</Card>;
        case 17: { const row = rows(r); return row.length > 0 ? <Row row={row[0]} client:load /> : <Counter initial={1} client:idle />; }
        default: return <div>{r.pick(TEXTS)}{r.pick(TEXTS)}{kids(r, depth)}</div>;
    }
}

function tree(r: Rand): JSXElement {
    return <div id="root">{kids(r, 0)}{node(r, 1)}</div>;
}

// --- plugin configurations ------------------------------------------------------------

/** Hook calls of configuration 3's plugin, by hook. */
const calls: number[] = [0, 0, 0];

/** A plugin with all three component hooks that claims nothing; its hooks change nothing. */
function claimNothing(): SSRPlugin {
    return {
        name: 'claim-nothing',
        server: {
            claims: { component: (_type: any) => false },
            resolveBoundary: () => { calls[0]++; return undefined; },
            transformComponentContext: () => { calls[1]++; },
            afterRenderComponent: () => { calls[2]++; }
        }
    };
}

function plugins(config: number): SSRPlugin[] {
    switch (config) {
        case 1: return packsWithClaims();
        case 2: return packsUndeclared();
        case 3: return [claimNothing()];
        default: return [];
    }
}

// --- the test -------------------------------------------------------------------------

function fnv(s: string): string {
    let h = 2166136261;
    for (let i = 0; i < s.length; i++) {
        h = (h ^ s.charCodeAt(i)) >>> 0;
        h = (h * 16777619) % 4294967296;
    }
    return String(h);
}

const SCENARIOS: string[] = ['small-page', 'large-table-1k', 'large-table', 'deep-tree'];

/** Case `i`'s tree (a fresh build for every render). */
function build(i: number, seed: number, noSlot: boolean, cases: number): JSXElement {
    if (i < SCENARIOS.length) return buildJsx(SCENARIOS[i] as any);
    if (i >= SCENARIOS.length + cases) return dataPage(i > SCENARIOS.length + cases);
    const r = new Rand(seed * 7919 + i);
    r.noSlot = noSlot;
    return tree(r);
}

async function render(config: number, el: JSXElement): Promise<string> {
    return await createSSR({ plugins: plugins(config) }).render(el);
}

function detachAll(): void {
    removeWriters();
    removeSsrWriter(Counter);
}

async function main(): Promise<void> {
    const args = process.argv.slice(2);
    const cases = Number(args[0]);
    const seed = Number(args[1]);
    const onVelt = args[2] === 'velt';
    const noSlot = args.includes('noslot');
    let mismatches = 0;
    let writerRan = 0;
    // from=<i>, to=<i>: only these cases (one build, ranges run side by side).
    let from = 0;
    // The two data pages come after the random cases.
    let to = SCENARIOS.length + cases + 2;
    for (const a of args) {
        if (a.startsWith('from=')) from = Number(a.slice(5));
        if (a.startsWith('to=')) to = Number(a.slice(3));
    }
    for (let i = from; i < to; i++) {
        for (let config = 0; config < 4; config++) {
            if (onVelt) detachAll();
            const walk = await render(config, build(i, seed, noSlot, cases));
            if (onVelt) {
                const before = calls[0] + calls[1] + calls[2];
                installWriters(false);
                if (config === 1) ssrWriter(Counter, counterW);
                const fast = await render(config, build(i, seed, noSlot, cases));
                detachAll();
                installWriters(true);
                if (config === 1) ssrWriter(Counter, counterW);
                const mixed = await render(config, build(i, seed, noSlot, cases));
                if (fast.includes('WRITER') || mixed.includes('WRITER')) writerRan++;
                if (fast !== walk || mixed !== walk) {
                    mismatches++;
                    if (mismatches <= 3) {
                        console.log('MISMATCH case ' + i + ' config ' + config + (fast !== walk ? ' fast' : '') + (mixed !== walk ? ' mixed' : ''));
                        console.log('  walk:  ' + walk.slice(0, 600));
                        console.log('  fast:  ' + fast.slice(0, 600));
                        console.log('  mixed: ' + mixed.slice(0, 600));
                    }
                }
                if (config === 3 && i === 0) console.log('config 3 hook calls in written renders of case 0: ' + (calls[0] + calls[1] + calls[2] - before));
            }
            console.log('case ' + i + ' ' + config + ' ' + fnv(walk) + ' ' + walk.length);
        }
    }
    console.log('mismatches ' + mismatches);
    console.log('claimed components that reached a writer ' + writerRan);
    console.log('config 3 hook calls ' + calls[0] + ' ' + calls[1] + ' ' + calls[2]);
}

main();
