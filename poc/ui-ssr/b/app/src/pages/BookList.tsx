import { component, signal } from "ui";
import { api, type Book } from "../api";
import { likes } from "../likes";
import { Link } from "../parts";

/** All books: loaded on the server, filtered and liked in the browser. */
export const BookList = component((_, cx) => {
  const server = cx.use(api);
  const books = cx.load("books", () => server.books());
  const filter = signal("");
  cx.title = "Books";

  return () => {
    const q = filter.value.toLowerCase();
    const shown = books.value.filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(q));
    return (
      <section>
        <h1>Books</h1>
        <p>
          <input class="filter" placeholder="Filter by title or author" model={filter} />
          <span class="count">
            {shown.length} of {books.value.length}
          </span>
        </p>
        <ul class="books">
          {shown.map((b) => (
            <Row key={b.id} book={b} />
          ))}
        </ul>
      </section>
    );
  };
});

const Row = component<{ book: Book }>((props, cx) => {
  const server = cx.use(api);
  const visit = cx.use(likes);
  const count = signal(props.book.likes);

  const like = async () => {
    count.value = await server.like(props.book.id);
    visit.add();
  };

  return () => {
    const { book } = props;
    return (
      <li class="book">
        <Link to={`/books/${book.id}`}>{book.title}</Link>
        <span class="author">
          {book.author}, {book.year}
        </span>
        <button class="like" onClick={like}>
          ♥ {count.value}
        </button>
      </li>
    );
  };
});
