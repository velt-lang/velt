import { serverFn, ServerFnError, type StandardSchemaV1 } from '@sigx/server';
import { store } from './store';
import { validateBook, type Book, type BookInput } from './data';

// Server functions. This module only runs on the server: the client build replaces it with
// fetch stubs that POST to /_sigx/fn/books/<name>. `id: 'books'` fixes the keys
// (`books/<name>`), so a server built without the Vite transform (the Velt one) answers the same
// keys the stubs call.

const BookInputSchema: StandardSchemaV1<BookInput> = {
    '~standard': {
        version: 1 as const,
        vendor: 'sigx-fullstack',
        validate: (value: unknown) => {
            const v = value as { title?: unknown; author?: unknown; year?: unknown };
            const input: BookInput = {
                title: typeof v?.title === 'string' ? v.title : '',
                author: typeof v?.author === 'string' ? v.author : '',
                year: typeof v?.year === 'string' ? v.year : String(v?.year ?? ''),
            };
            const errors = validateBook(input);
            return errors.length === 0
                ? { value: input }
                : { issues: errors.map((e) => ({ message: e.message, path: [e.field] })) };
        },
    },
};

export const listBooks = serverFn({
    id: 'books',
    allowAnonymous: true,
    handler: async (): Promise<Book[]> => store.list(),
});

export const getBook = serverFn({
    id: 'books',
    allowAnonymous: true,
    handler: async ({ input }: { input: number }): Promise<Book | null> => {
        if (!Number.isInteger(input)) throw new ServerFnError(400, 'id must be an integer');
        return store.get(input);
    },
});

export const addBook = serverFn({
    id: 'books',
    allowAnonymous: true,
    input: BookInputSchema,
    handler: async ({ input }): Promise<Book> => store.add(input),
});

export const likeBook = serverFn({
    id: 'books',
    allowAnonymous: true,
    handler: async ({ input }: { input: number }): Promise<number> => {
        const likes = store.like(input);
        if (likes === null) throw new ServerFnError(404, `no book ${input}`);
        return likes;
    },
});
