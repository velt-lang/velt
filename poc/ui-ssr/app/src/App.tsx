import { component, computed, Show } from "ui";
import { likes } from "./likes";
import { BookList } from "./pages/BookList";
import { Link } from "./parts";
import { router } from "./router";

export function App() {
  return component((cx) => {
    const { path } = cx.use(router);
    const list = computed(() => path.value === "/books" || path.value === "/");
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
          <Show when={list}>{() => <BookList />}</Show>
        </main>
      </>
    );
  });
}
