import { store } from '../store';
import { validateBook, type BookInput } from '../data';

// The JSON API. It uses no sigx, so it also runs on its own (server/api-only.velt).

/** What `POST /api/books` takes. */
interface BookBody {
    title?: string;
    author?: string;
    year?: number | string;
}

function json(body: unknown, status = 200): Response {
    return new Response(JSON.stringify(body), {
        status,
        headers: { 'content-type': 'application/json; charset=utf-8' },
    });
}

/** `/api/books`: GET lists, POST adds (validated); `/api/books/<id>`: GET one. */
export async function api(request: Request, path: string): Promise<Response> {
    if (path === '/api/books') {
        if (request.method === 'GET') return json(store.list());
        if (request.method !== 'POST') return json({ error: 'method not allowed' }, 405);
        if (!(request.headers.get('content-type') ?? '').startsWith('application/json')) {
            return json({ error: 'content-type must be application/json' }, 415);
        }
        // The body's shape: anything else (another type for a field, not JSON) is a 400.
        let body: BookBody;
        try {
            body = JSON.parse(await request.text()) as BookBody;
        } catch {
            return json({ error: 'invalid JSON' }, 400);
        }
        const year = body.year ?? '';
        const input: BookInput = {
            title: body.title ?? '',
            author: body.author ?? '',
            year: typeof year === 'number' ? String(year) : year,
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
