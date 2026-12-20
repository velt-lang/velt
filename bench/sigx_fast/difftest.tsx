/**
 * Differential test of the SSR fast path (#379 option B prototype): every case renders through
 * sigx's walk (writers off), through the writers (fast) and with the mixed writers (Row without a
 * writer, every other Level through sigx), in one binary; the three must be the same bytes.
 *
 * difftest <cases> <seed> <velt|node> [noslot]: the cases are the four benchmark scenarios, then `cases`
 * random trees (seeded) that mix the fast components (Card, Row, Table, Level) with components
 * that have no writer (Box, Label, Pair, Slotted), host elements with attributes to escape,
 * adjacent text, null/true/false children, numbers, keyed arrays, conditionals and named-slot
 * children (which make Card's writer decline). Prints one line per case,
 * `case <i> <fnv1a of the walk's HTML> <bytes>`, then `mismatches <n>`; under `node` only the
 * walk runs (Node's sigx has no writers), and the two outputs' case lines must be equal.
 */
import { renderToString } from '../../packages/server-renderer/src/server/index.ts';
import { component, type JSXElement } from 'sigx';
import { buildJsx, Card, Row, Table, Level } from '../../benchmarks/src/scenarios/build-jsx.tsx';
import type { TableRow } from '../../benchmarks/src/scenarios/data.ts';
import { installFast, uninstallFast } from './fast.ts';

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

// --- the generator ------------------------------------------------------------------

/** A deterministic generator (an LCG on numbers that stay exact in a double). */
class Rand {
    s: number;
    /** No named-slot children (the precompile bug: they do not reach their slot on Velt). */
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
    let k = depth >= 4 ? r.int(4) : r.int(16);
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
        default: return <div>{r.pick(TEXTS)}{r.pick(TEXTS)}{kids(r, depth)}</div>;
    }
}

function tree(r: Rand): JSXElement {
    return <div id="root">{kids(r, 0)}{node(r, 1)}</div>;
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

/** Case `i`'s tree (a fresh build each call: a render consumes nothing, but stay independent). */
function build(i: number, seed: number, noSlot: boolean): JSXElement {
    if (i < SCENARIOS.length) return buildJsx(SCENARIOS[i] as any);
    const r = new Rand(seed * 7919 + i);
    r.noSlot = noSlot;
    return tree(r);
}

async function main(): Promise<void> {
    const args = process.argv.slice(2);
    const cases = Number(args[0]);
    const seed = Number(args[1]);
    const onVelt = args[2] === 'velt';
    const noSlot = args.length > 3 && args[3] === 'noslot';
    let mismatches = 0;
    for (let i = 0; i < SCENARIOS.length + cases; i++) {
        if (onVelt) uninstallFast();
        const walk = await renderToString(build(i, seed, noSlot));
        if (onVelt) {
            installFast(false);
            const fast = await renderToString(build(i, seed, noSlot));
            uninstallFast();
            installFast(true);
            const mixed = await renderToString(build(i, seed, noSlot));
            if (fast !== walk || mixed !== walk) {
                mismatches++;
                if (mismatches <= 3) {
                    console.log('MISMATCH case ' + i + (fast !== walk ? ' fast' : '') + (mixed !== walk ? ' mixed' : ''));
                    console.log('  walk:  ' + walk.slice(0, 600));
                    console.log('  fast:  ' + fast.slice(0, 600));
                    console.log('  mixed: ' + mixed.slice(0, 600));
                }
            }
        }
        console.log('case ' + i + ' ' + fnv(walk) + ' ' + walk.length);
    }
    console.log('mismatches ' + mismatches);
}

main();
