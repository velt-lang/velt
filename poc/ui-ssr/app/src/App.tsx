import { component, Match } from "ui";
import { likes } from "./likes";
import { BookDetail } from "./pages/BookDetail";
import { BookList } from "./pages/BookList";
import { NewBook } from "./pages/NewBook";
import { Link } from "./parts";
import { router } from "./router";

export function App() {
  return component((cx) => (
    <>
      <header>
        <strong>Books on Velt</strong>
        <nav>
          <Link to="/books">Books</Link>
          <Link to="/books/new">Add a book</Link>
        </nav>
        <span class="liked">Likes this visit: {cx.use(likes).count}</span>
      </header>
      <main>
        <Match on={cx.use(router).place}>
          {(place) => {
            switch (place.page) {
              case "list":
                return <BookList />;
              case "book":
                return <BookDetail id={place.id} />;
              case "new":
                return <NewBook />;
              default:
                return <p class="error">Page not found.</p>;
            }
          }}
        </Match>
      </main>
    </>
  ));
}
