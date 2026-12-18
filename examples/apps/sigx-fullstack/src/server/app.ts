import { createFetchHandler } from '@sigx/server-renderer/server';
import { handleServerFnRequest, matchesServerFn } from '@sigx/server/server';
import { createApp } from '../entry-server';
import { addBook, getBook, likeBook, listBooks } from '../api.server';
import { api } from './api';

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
