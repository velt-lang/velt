import { component } from "ui";
import { likes } from "./likes";
import { BookDetail } from "./pages/BookDetail";
import { BookList } from "./pages/BookList";
import { NewBook } from "./pages/NewBook";
import { Link } from "./parts";
import { router } from "./router";

export const App = component((_, cx) => {
  const here = cx.use(router);
  const visit = cx.use(likes);
  return () => {
    const place = here.place.value;
    return (
      <>
        <header>
          <strong>Books on Velt</strong>
          <nav>
            <Link to="/books">Books</Link>
            <Link to="/books/new">Add a book</Link>
          </nav>
          <span class="liked">Likes this visit: {visit.count.value}</span>
        </header>
        <main>
          {place.page === "list" && <BookList />}
          {place.page === "book" && <BookDetail key={place.id} id={place.id} />}
          {place.page === "new" && <NewBook />}
          {place.page === "missing" && <p class="error">Page not found.</p>}
        </main>
      </>
    );
  };
});
