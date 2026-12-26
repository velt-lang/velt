// hot <scenario> <n>: does a scenario n times in one program and prints a sum of what it made, for
// instructions per round ((n2 - n1) / rounds) without start-up.
//   page    bench/sigx_page's own page: useData with keys, getters and a fetcher that rejects
//   table   200 rows of js-framework-benchmark's table, a component each
//   small   a header, a card with a signal, a list of ten
//   deep    components nested 100 deep
//   signals writes to a signal's object with a computed and an effect reading it
import { component, useData } from '@sigx/runtime-core';
import { signal, computed, effect } from '@sigx/reactivity';
import { renderToString } from '@sigx/server-renderer/server';
import { buildItems, buildRows, LargeTable, SmallPage } from './pages';

async function fetchFlaky(): Promise<{ ok: string }> { return { ok: 'x' }; }
async function failing(): Promise<{ ok: string }> { throw new Error('no luck'); }
const lateKey = (q: string): (() => string) => () => 'late:' + q;
const Flaky = component(() => {
    const flaky = useData('flaky', fetchFlaky);
    const bad = useData('bad', failing);
    const late = useData(lateKey('a'), async (k) => k + '!');
    const inline = useData(() => 'inline', async (k) => k + '?');
    return () => (
        <div>
            {flaky.match({ error: (e) => <p>{e.message}</p>, ready: (v) => <p>{v.ok}</p> })}
            {bad.match({ error: (e) => <p>error {e.message}</p>, ready: (v) => <p>{v.ok}</p> })}
            {late.match({ error: (e) => <p>{e.message}</p>, ready: (v) => <i>{v}</i> })}
            {inline.match({ error: (e) => <p>{e.message}</p>, ready: (v) => <b>{v}</b> })}
        </div>
    );
});
const Deep = component<{ depth: number }>((ctx) => {
    return () => (
        <div class="level">{ctx.props.depth > 0 ? <Deep depth={ctx.props.depth - 1} /> : <span>end</span>}</div>
    );
});

function hash(h: number, s: string): number {
    for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) % 1000000007;
    return h;
}

function signals(n: number): number {
    const state = signal({ count: 0, other: 1 });
    const double = computed(() => state.count * 2);
    let seen = 0;
    effect(() => { seen += double.value + state.other; });
    for (let i = 0; i < n * 100; i++) state.count = i;
    return seen;
}

async function main(): Promise<void> {
    const args = process.argv.slice(2);
    const what = args[0];
    const n = Number(args[1]);
    if (what === 'signals') { console.log(what, n, signals(n)); return; }
    const rows = buildRows(200);
    const items = buildItems();
    let h = 0;
    let last = '';
    for (let i = 0; i < n; i++) {
        let html = '';
        if (what === 'page') html = await renderToString(<Flaky />);
        else if (what === 'table') html = await renderToString(<LargeTable rows={rows} selected={7} />);
        else if (what === 'small') html = await renderToString(<SmallPage user="Ada" items={items} />);
        else html = await renderToString(<Deep depth={100} />);
        last = html;
        h += html.length;
    }
    // (Once: a hash of every page cost more than some changes measured with it.)
    h = hash(h, last);
    console.log(what, n, h);
}
void main();
