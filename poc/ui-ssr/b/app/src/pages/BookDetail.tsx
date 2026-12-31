import { component } from "ui";
import { api } from "../api";
import { Card, Link } from "../parts";

/** One book. The page waits for the book, not for its reviews: they follow when they are there. */
export const BookDetail = component<{ id: number }>((props, cx) => {
  const { id } = props;
  const server = cx.use(api);
  const book = cx.load(`book ${id}`, () => server.book(id));
  cx.title = "Book";

  return () => {
    const b = book.value;
    return (
      <section>
        {b === null ? (
          <p class="error">No book {id}.</p>
        ) : (
          <Card title={b.title} foot={<Link to="/books">All books</Link>}>
            <>
              <p>
                by <strong>{b.author}</strong>, {b.year}
              </p>
              <p class="likes">{b.likes} likes</p>
            </>
          </Card>
        )}
        <h2>Reviews</h2>
        <Reviews id={id} />
      </section>
    );
  };
});

const Reviews = component<{ id: number }>((props, cx) => {
  const { id } = props;
  const server = cx.use(api);
  const reviews = cx.loadLate(`reviews ${id}`, () => server.reviews(id));

  return () => {
    if (reviews.failed) {
      return (
        <p class="error">
          The reviews could not be loaded. <button onClick={() => reviews.reload()}>Try again</button>
        </p>
      );
    }
    const list = reviews.value;
    if (list === undefined) {
      return <p class="loading">Loading…</p>;
    }
    return (
      <ul class="reviews">
        {list.map((r) => (
          <li key={r.who}>
            <b>{r.who}</b>: {r.text}
          </li>
        ))}
      </ul>
    );
  };
});
