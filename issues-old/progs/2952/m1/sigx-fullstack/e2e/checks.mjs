// The end-to-end checks, run against a server at `base` (Velt or Node). Each check throws on
// failure; `run` prints one line per check.
import assert from 'node:assert/strict';

const BOT = 'Mozilla/5.0 (compatible; Googlebot/2.1)';

/** A page as a crawler gets it: the whole document, no streaming scripts. */
export async function fetchDocument(base, path, { bot = true } = {}) {
    const res = await fetch(base + path, { headers: bot ? { 'user-agent': BOT } : {} });
    return { status: res.status, type: res.headers.get('content-type') ?? '', html: await res.text() };
}

async function json(base, path, init) {
    const res = await fetch(base + path, init);
    return { status: res.status, body: await res.json() };
}

/** SSR with no JavaScript: each page's markup is in the HTML. */
async function ssrHtml(base) {
    const list = await fetchDocument(base, '/books');
    assert.equal(list.status, 200);
    assert.match(list.type, /text\/html/);
    assert.match(list.html, /<title>Books · sigx on Velt<\/title>/);
    for (const title of ['The Left Hand of Darkness', 'Kindred', 'The Dispossessed', 'Solaris']) {
        assert.ok(list.html.includes(`>${title}</a>`), `list page lists ${title}`);
    }
    const detail = await fetchDocument(base, '/books/2');
    assert.match(detail.html, /<h1>Kindred<\/h1>/);
    assert.match(detail.html, /by <strong>Octavia E. Butler<\/strong>/);
    const form = await fetchDocument(base, '/books/new');
    assert.match(form.html, /<form class="new-book">/);
    assert.match(form.html, /<input name="title" value="">/);
    const missing = await fetchDocument(base, '/nowhere');
    assert.match(missing.html, /Page not found\./);
}

/** A browser that streams: the shell first, then the data with a replacement script. */
async function streaming(base) {
    const page = await fetchDocument(base, '/books', { bot: false });
    assert.match(page.html, /<p class="loading">Loading…<\/p>/, 'the shell has the pending state');
    assert.match(page.html, /window\.__SIGX_ASYNC__=/, 'the data follows for hydration');
    assert.match(page.html, /\$SIGX_REPLACE\(/);
}

/** The JSON API: list, one, add with validation, errors. */
async function jsonApi(base) {
    const list = await json(base, '/api/books');
    assert.equal(list.status, 200);
    assert.ok(Array.isArray(list.body) && list.body.length >= 4);
    const one = await json(base, '/api/books/1');
    assert.equal(one.status, 200);
    assert.equal(one.body.title, 'The Left Hand of Darkness');
    const none = await json(base, '/api/books/999');
    assert.equal(none.status, 404);
    assert.deepEqual(none.body, { error: 'no book 999' });
    const post = (body, type = 'application/json') =>
        json(base, '/api/books', { method: 'POST', headers: { 'content-type': type }, body });
    const bad = await post(JSON.stringify({ title: '', author: 'A', year: 99 }));
    assert.equal(bad.status, 400);
    assert.deepEqual(bad.body.errors.map((e) => e.field), ['title', 'year']);
    assert.equal((await post('{not json')).status, 400);
    assert.equal((await post('x', 'text/plain')).status, 415);
    const made = await post(JSON.stringify({ title: 'Roadside Picnic', author: 'A. and B. Strugatsky', year: 1972 }));
    assert.equal(made.status, 201);
    assert.equal(made.body.title, 'Roadside Picnic');
    const again = await json(base, `/api/books/${made.body.id}`);
    assert.equal(again.body.author, 'A. and B. Strugatsky');
}

/** A server function over the wire, in sigx's format (what the client stubs send). */
async function serverFnWire(base) {
    const call = (name, args) =>
        fetch(`${base}/_sigx/fn/books/${name}`, {
            method: 'POST',
            headers: { 'content-type': 'application/json', origin: base },
            body: JSON.stringify({ args }),
        });
    const ok = await call('getBook', [3]);
    assert.equal(ok.status, 200);
    assert.match(await ok.text(), /The Dispossessed/);
    const invalid = await call('addBook', [{ title: '', author: '', year: 'x' }]);
    assert.equal(invalid.status, 400);
    assert.equal((await call('nope', [])).status, 404);
}

/** Hydration in Chromium: no mismatch, no re-render, clicks, navigation, server functions. */
async function browser(base, chromium) {
    const b = await chromium.launch();
    try {
        const page = await b.newPage();
        const logs = [];
        page.on('console', (m) => {
            if (m.type() === 'warning' || m.type() === 'error') logs.push(`${m.type()}: ${m.text()}`);
        });
        page.on('pageerror', (e) => logs.push(`pageerror: ${e.message}`));
        // Counts the elements removed from #app after parsing ends (the streamed replacements
        // happen while parsing): hydration that adopts the server's DOM removes none.
        await page.addInitScript(() => {
            window.__removed = 0;
            document.addEventListener('readystatechange', () => {
                if (document.readyState !== 'interactive') return;
                const app = document.getElementById('app');
                new MutationObserver((records) => {
                    for (const r of records) {
                        for (const n of r.removedNodes) if (n.nodeType === 1) window.__removed++;
                    }
                }).observe(app, { childList: true, subtree: true });
            });
        });
        let fnCalls = 0;
        page.on('request', (r) => { if (r.url().includes('/_sigx/fn/')) fnCalls++; });

        await page.goto(base + '/books');
        await page.waitForLoadState('load');
        assert.equal(fnCalls, 0, 'hydration restored the list without a server-function call');
        const firstItem = await page.locator('li.book').first().elementHandle();
        // Hydrated when a click reaches its handler.
        const likeButton = page.locator('li.book[data-id="1"] button.like');
        const before = Number((await likeButton.innerText()).replace('♥', '').trim());
        await likeButton.click();
        await page.locator('span.liked', { hasText: 'Likes this visit: 1' }).waitFor();
        await page.locator('li.book[data-id="1"] button.like', { hasText: `♥ ${before + 1}` }).waitFor();
        assert.equal(await firstItem.evaluate((n) => n.isConnected), true, 'the server-rendered row is kept');
        assert.equal(await page.evaluate(() => window.__removed), 0, 'hydration removed no element');
        assert.equal(fnCalls, 2, 'a like is one call, and the list refresh another');

        // Client state: the filter.
        await page.locator('input.filter').fill('le guin');
        await page.waitForFunction(() => document.querySelectorAll('li.book').length === 2);

        // Client navigation (no page load) to the detail page, loaded by a server function.
        await page.evaluate(() => { window.__samePage = true; });
        await page.locator('input.filter').fill('');
        await page.locator('a', { hasText: 'Kindred' }).click();
        await page.locator('article.detail h1', { hasText: 'Kindred' }).waitFor();
        assert.equal(new URL(page.url()).pathname, '/books/2');
        assert.equal(await page.evaluate(() => window.__samePage), true, 'navigated without a load');
        await page.goBack();
        await page.locator('ul.books').waitFor();

        // The form: server-side validation errors, then a book added.
        await page.locator('nav a', { hasText: 'Add a book' }).click();
        await page.locator('form.new-book').waitFor();
        await page.locator('button[type="submit"]').click();
        await page.locator('ul.errors li', { hasText: 'title is required' }).waitFor();
        await page.locator('input[name="title"]').fill('The Fifth Season');
        await page.locator('input[name="author"]').fill('N. K. Jemisin');
        await page.locator('input[name="year"]').fill('2015');
        await page.locator('button[type="submit"]').click();
        await page.locator('article.detail h1', { hasText: 'The Fifth Season' }).waitFor();
        assert.match(new URL(page.url()).pathname, /^\/books\/\d+$/);

        // A page loaded directly hydrates too.
        await page.goto(base + '/books/2');
        await page.locator('article.detail h1', { hasText: 'Kindred' }).waitFor();
        await page.locator('nav a', { hasText: 'Books' }).click();
        await page.locator('li.book').first().waitFor();
        // The browser logs the form's expected 400 (the validation answer) as a failed resource.
        const unexpected = logs.filter((l) => !/Failed to load resource: .* 400 \(Bad Request\)/.test(l));
        assert.deepEqual(unexpected, [], 'no other warnings or errors in the browser console');
    } finally {
        await b.close();
    }
}

export const CHECKS = { ssrHtml, streaming, jsonApi, serverFnWire, browser };

export async function run(base, chromium, names = Object.keys(CHECKS)) {
    let failed = 0;
    for (const name of names) {
        const t0 = performance.now();
        try {
            await CHECKS[name](base, chromium);
            console.log(`ok   ${name} (${Math.round(performance.now() - t0)} ms)`);
        } catch (e) {
            failed++;
            console.log(`FAIL ${name}: ${e.stack ?? e}`);
        }
    }
    return failed;
}
