import { component, useData, useHead } from 'sigx';
import { listBooks, likeBook } from '../api.server';
import { useRouter } from '../router';
import type { Book } from '../data';

/** All books: loaded by a server function, filtered in the browser, liked through another. */
export const BookList = component(({ signal }) => {
    const router = useRouter();
    const books = useData(listBooks);
    const filter = signal({ text: '' });
    const liked = signal({ count: 0 });
    useHead({ title: 'Books' });

    const like = async (book: Book): Promise<void> => {
        await likeBook(book.id);
        liked.count += 1;
        await books.refresh();
    };

    const row = (book: Book) => (
        <li class="book" data-id={String(book.id)}>
            <a
                href={`/books/${book.id}`}
                onClick={(e) => { (e as MouseEvent).preventDefault(); router.navigate(`/books/${book.id}`); }}
            >{book.title}</a>
            <span class="author">{book.author}, {String(book.year)}</span>
            <button class="like" onClick={() => { void like(book); }}>♥ {String(book.likes)}</button>
        </li>
    );

    return () => (
        <section>
            <h1>Books</h1>
            <p>
                <input
                    class="filter"
                    placeholder="Filter by title or author"
                    value={filter.text}
                    onInput={(e) => { filter.text = (e.target as HTMLInputElement).value; }}
                />
                <span class="liked">Likes this visit: {String(liked.count)}</span>
            </p>
            {books.match({
                pending: () => <p class="loading">Loading…</p>,
                error: (e) => <p class="error">{e.message}</p>,
                ready: (list: Book[]) => {
                    const q = filter.text.toLowerCase();
                    const shown = list.filter((b) =>
                        q === '' || b.title.toLowerCase().includes(q) || b.author.toLowerCase().includes(q));
                    return (
                        <ul class="books">
                            {shown.map(row)}
                        </ul>
                    );
                },
            })}
        </section>
    );
});
