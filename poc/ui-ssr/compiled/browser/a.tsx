// Model A: the library as it is in ui/browser.
import { component, computed, For, signal, type Signal } from "ui";
import { Owner, owned } from "../../ui/browser/owner";
import { build } from "../../ui/browser/signal";
import { Cursor, place } from "../../ui/browser/place";
import type { Book, Page } from "./data";

function Shelf({ books, selected }: { books: Signal<Book[]>; selected: Signal<number> }) {
  const filter = signal("");
  const shown = computed(() => {
    const q = filter.value.toLowerCase();
    return books.value.filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(q));
  });
  const count = computed(() => shown.value.length);
  const all = computed(() => books.value.length);
  return (
    <>
      <p>
        <input class="filter" model={filter} />
        <span class="count">
          {count} of {all}
        </span>
      </p>
      <ul class="books">
        <For each={shown} by={(b) => b.id}>
          {(b) => <Row book={b} selected={selected} />}
        </For>
      </ul>
    </>
  );
}

function Row({ book, selected }: { book: Book; selected: Signal<number> }) {
  return component(() => {
    const count = signal(book.likes);
    return (
      <li class={computed(() => (selected.value === book.id ? "book on" : "book"))}>
        <a href={`/books/${book.id}`}>{book.title}</a>
        <span class="author">
          {book.author}, {book.year}
        </span>
        <button class="like" onClick={() => (count.value += 1)}>
          ♥ {count}
        </button>
      </li>
    );
  });
}

let books: Signal<Book[]>, selected: Signal<number>, own: Owner, at: HTMLElement;
function start(root: HTMLElement, list: Book[], hydrate: boolean): void {
  at = root;
  books = signal(list);
  selected = signal(0);
  own = new Owner(null);
  owned(own, () => build(() => place(<Shelf books={books} selected={selected} />, new Cursor(root, null, hydrate))));
}
(globalThis as any).page = {
  mount: (root, list) => start(root, list, false),
  hydrate: (root, list) => start(root, list, true),
  setBooks: (change) => (books.value = change(books.peek())),
  select: (id) => (selected.value = id),
  unmount: () => (own.end(), (at.textContent = "")),
} satisfies Page;
