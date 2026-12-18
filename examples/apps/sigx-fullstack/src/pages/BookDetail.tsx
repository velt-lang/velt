import { component, useData, useHead, type Define } from 'sigx';
import { getBook } from '../api.server';
import type { Book } from '../data';

/** One book, loaded by a server function whose input is the id from the URL. */
export const BookDetail = component<Define.Prop<'id', number, true>>(({ props }) => {
    const book = useData(() => [getBook, props.id] as const);
    useHead({ title: `Book ${props.id}` });
    return () => (
        <section>
            {book.match({
                pending: () => <p class="loading">Loading…</p>,
                error: (e) => <p class="error">{e.message}</p>,
                ready: (b: Book | null) =>
                    b === null ? (
                        <p class="error">No book {String(props.id)}.</p>
                    ) : (
                        <article class="detail">
                            <h1>{b.title}</h1>
                            <p>by <strong>{b.author}</strong>, {String(b.year)}</p>
                            <p class="likes">{String(b.likes)} likes</p>
                        </article>
                    ),
            })}
        </section>
    );
});
