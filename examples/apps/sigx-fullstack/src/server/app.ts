import { createFetchHandler } from '@sigx/server-renderer/server';
import { handleServerFnRequest, matchesServerFn } from '@sigx/server/server';
import { createApp } from '../entry-server';
import { addBook, getBook, likeBook, listBooks } from '../api.server';
import { store } from '../store';
import { validateBook, type BookInput } from '../data';

// The request handler, the same on every server runtime: the Velt server (server/main.velt) and
// Node (node/server.mjs) each read the template, serve the client build's files, and hand every
// other request here. Order: JSON API, server functions, then the document.

/** The server functions by key. The client stubs call `/_sigx/fn/<key>`. */
const functions: Record<string, unknown> = {
    'books/listBooks': listBooks,
    'books/getBook': getBook,
    'books/addBook': addBook,
    'books/likeBook': likeBook,
};

// The Vite transform stamps each function's key on it; a server compiled without Vite stamps it
// here (the same value), so `useData(listBooks)` keys its data as the browser does.
listBooks.__sigxKey = 'books/listBooks';
getBook.__sigxKey = 'books/getBook';
addBook.__sigxKey = 'books/addBook';
likeBook.__sigxKey = 'books/likeBook';

function json(body: unknown, status = 200): Response {
    return new Response(JSON.stringify(body), {
        status,
        headers: { 'content-type': 'application/json; charset=utf-8' },
    });
}

/** `/api/books`: GET lists, POST adds (validated); `/api/books/<id>`: GET one. */
async function api(request: Request, path: string): Promise<Response> {
    if (path === '/api/books') {
        if (request.method === 'GET') return json(store.list());
        if (request.method !== 'POST') return json({ error: 'method not allowed' }, 405);
        if (!(request.headers.get('content-type') ?? '').startsWith('application/json')) {
            return json({ error: 'content-type must be application/json' }, 415);
        }
        let body: unknown;
        try {
            body = JSON.parse(await request.text());
        } catch {
            return json({ error: 'invalid JSON' }, 400);
        }
        const v = body as { title?: unknown; author?: unknown; year?: unknown } | null;
        const input: BookInput = {
            title: typeof v?.title === 'string' ? v.title : '',
            author: typeof v?.author === 'string' ? v.author : '',
            year: typeof v?.year === 'number' ? String(v.year) : typeof v?.year === 'string' ? v.year : '',
        };
        const errors = validateBook(input);
        if (errors.length > 0) return json({ errors }, 400);
        return json(store.add(input), 201);
    }
    const m = /^\/api\/books\/(\d+)$/.exec(path);
    if (m !== null) {
        if (request.method !== 'GET') return json({ error: 'method not allowed' }, 405);
        const book = store.get(Number(m[1]));
        return book === null ? json({ error: `no book ${m[1]}` }, 404) : json(book);
    }
    return json({ error: 'not found' }, 404);
}

export function createHandler(template: string): (request: Request) => Promise<Response> {
    const documents = createFetchHandler({
        template,
        app: (url: string) => createApp(url),
    });
    return async (request: Request): Promise<Response> => {
        const path = new URL(request.url).pathname;
        if (path.startsWith('/api/')) return api(request, path);
        if (matchesServerFn(request)) {
            return handleServerFnRequest(request, {
                resolve: (key: string) => functions[key] ?? null,
            });
        }
        return documents(request);
    };
}
