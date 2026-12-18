// Under `velt dev`: three edits while a browser page stays open. Each edit is timed from the
// file write to the first response that shows it, and the in-memory catalog and the open page
// are checked after each one.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

async function edit(dir, file, from, to) {
    const path = join(dir, file);
    const text = await readFile(path, 'utf8');
    assert.ok(text.includes(from), `${file} contains ${from}`);
    await writeFile(path, text.replace(from, to));
    return performance.now();
}

/** Polls `probe` until it returns true; the milliseconds from `t0`. */
async function until(t0, probe, limitMs = 60_000) {
    for (;;) {
        if (await probe().catch(() => false)) return Math.round(performance.now() - t0);
        if (performance.now() - t0 > limitMs) throw new Error(`not seen within ${limitMs} ms`);
        await new Promise((r) => setTimeout(r, 20));
    }
}

const likesOf = async (base, id) => (await (await fetch(`${base}/api/books/${id}`)).json()).likes;

/** What `velt dev` printed since `mark` characters, for the report. */
const since = (dev, mark) => dev.output().slice(mark).trim().split('\n').filter(Boolean).slice(-3).join(' | ');

export async function hotReload(base, dir, dev, chromium) {
    const b = await chromium.launch();
    let failed = 0;
    try {
        const page = await b.newPage();
        await page.goto(base + '/books');
        await page.evaluate(() => { window.__samePage = true; });
        const like = page.locator('li.book[data-id="2"] button.like');
        await like.click();
        await until(performance.now(), async () => (await likesOf(base, 2)) > 0);
        let likes = await likesOf(base, 2);

        const steps = [
            {
                name: 'server component (src/App.tsx)',
                file: 'src/App.tsx', from: '<strong>sigx on Velt</strong>', to: '<strong>sigx on Velt, edited</strong>',
                seen: async () => (await (await fetch(`${base}/books/new`)).text()).includes('sigx on Velt, edited'),
            },
            {
                name: 'server function (src/api.server.ts)',
                file: 'src/api.server.ts', from: 'handler: async (): Promise<Book[]> => store.list(),',
                to: 'handler: async (): Promise<Book[]> => store.list().reverse(),',
                seen: async () => {
                    const res = await fetch(`${base}/_sigx/fn/books/listBooks`, {
                        method: 'POST', headers: { 'content-type': 'application/json', origin: base }, body: '{"args":[]}',
                    });
                    return (await res.json()).data[0].id !== 1;
                },
            },
            {
                name: 'API handler (src/server/app.ts)',
                file: 'src/server/app.ts', from: "return json({ error: 'not found' }, 404);",
                to: "return json({ error: 'no such endpoint' }, 404);",
                seen: async () => (await (await fetch(`${base}/api/nothing`)).json()).error === 'no such endpoint',
            },
        ];
        for (const step of steps) {
            const mark = dev.output().length;
            try {
                const ms = await until(await edit(dir, step.file, step.from, step.to), step.seen);
                const kept = (await likesOf(base, 2)) === likes;
                // The open page still works: a click reaches the (new) server.
                const before = await likesOf(base, 2);
                await like.click();
                await until(performance.now(), async () => (await likesOf(base, 2)) === before + 1, 10_000);
                likes = before + 1;
                const samePage = await page.evaluate(() => window.__samePage === true);
                console.log(`ok   hot reload: ${step.name}: ${ms} ms, catalog ${kept ? 'kept' : 'reset'}, ` +
                    `open page ${samePage ? 'kept and working' : 'reloaded'} [velt dev: ${since(dev, mark)}]`);
                assert.ok(samePage, 'the open page was not reloaded');
            } catch (e) {
                failed++;
                console.log(`FAIL hot reload: ${step.name}: ${e.stack ?? e}\n[velt dev: ${since(dev, mark)}]`);
            }
        }
    } finally {
        await b.close();
    }
    return failed;
}
