import { Await, component, For } from "ui";
import { api } from "../api";
import { Card, Link } from "../parts";

/** One book. The page waits for the book, not for its reviews: they follow when they are there. */
export function BookDetail({ id }: { id: number }) {
  return component((cx) => {
    const server = cx.use(api);
    const book = cx.load(`book ${id}`, () => server.book(id));
    const reviews = cx.load(`reviews ${id}`, () => server.reviews(id));
    cx.title = "Book";
    return (
      <section>
        <Await of={book}>
          {(b) =>
            b === null ? (
              <p class="error">No book {id}.</p>
            ) : (
              <Card title={b.title} foot={<Link to="/books">All books</Link>}>
                <p>
                  by <strong>{b.author}</strong>, {b.year}
                </p>
                <p class="likes">{b.likes} likes</p>
              </Card>
            )
          }
        </Await>
        <h2>Reviews</h2>
        <Await
          of={reviews}
          pending={<p class="loading">Loading…</p>}
          error={(message) => (
            <p class="error">
              {message} <button onClick={() => reviews.reload()}>Try again</button>
            </p>
          )}
        >
          {(list) => (
            <ul class="reviews">
              <For each={list} by={(r) => r.who}>
                {(r) => (
                  <li>
                    <b>{r.who}</b>: {r.text}
                  </li>
                )}
              </For>
            </ul>
          )}
        </Await>
      </section>
    );
  });
}
