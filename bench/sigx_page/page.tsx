import { component, useData } from '@sigx/runtime-core';
import { renderToString } from '@sigx/server-renderer/server';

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
async function main(): Promise<void> { console.log(await renderToString(<Flaky />)); }
void main();
