import { component, Match } from "ui";
import { likes } from "./likes";
import { BookDetail } from "./pages/BookDetail";
import { BookList } from "./pages/BookList";
import { NewBook } from "./pages/NewBook";
import { Link } from "./parts";
import { router } from "./router";

export function App() {
  return component((cx) => {
    const here = cx.use(router);
    return (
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
          <Match on={here.path}>
            {() => {
              switch (here.page.value) {
                case "list":
                  return <BookList />;
                case "book":
                  return <BookDetail id={here.id} />;
                case "new":
                  return <NewBook />;
                default:
                  return <p class="error">Page not found.</p>;
              }
            }}
          </Match>
        </main>
      </>
    );
  });
}
