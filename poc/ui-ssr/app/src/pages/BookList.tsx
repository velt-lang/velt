import { Await, component, computed, For, signal } from "ui";
import { api, type Book } from "../api";
import { likes } from "../likes";
import { Link } from "../parts";

/** All books: loaded on the server, filtered and liked in the browser. */
export function BookList() {
  return component((cx) => {
    const server = cx.use(api);
    const books = cx.load("books", () => server.books());
    cx.title = "Books";
    return (
      <section>
        <h1>Books</h1>
        <Await of={books}>{(list) => <Shelf books={list} />}</Await>
      </section>
    );
  });
}

function Shelf({ books }: { books: Book[] }) {
  const filter = signal("");
  const shown = computed(() => {
    const q = filter.value.toLowerCase();
    return books.filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(q));
  });
  const count = computed(() => shown.value.length);

  return (
    <>
      <p>
        <input class="filter" placeholder="Filter by title or author" model={filter} />
        <span class="count">
          {count} of {books.length}
        </span>
      </p>
      <ul class="books">
        <For each={shown} by={(b) => b.id}>
          {(b) => <Row book={b} />}
        </For>
      </ul>
    </>
  );
}

function Row({ book }: { book: Book }) {
  return component((cx) => {
    const server = cx.use(api);
    const visit = cx.use(likes);
    const count = signal(book.likes);

    const like = async () => {
      count.value = await server.like(book.id);
      visit.add();
    };

    return (
      <li class="book">
        <Link to={`/books/${book.id}`}>{book.title}</Link>
        <span class="author">
          {book.author}, {book.year}
        </span>
        <button class="like" onClick={like}>
          ♥ {count}
        </button>
      </li>
    );
  });
}
