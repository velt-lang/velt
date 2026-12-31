// Model A on the server: the same components as browser/a.tsx.
import { component, computed, For, signal, type Signal } from "ui";
import { Cx, renderNow } from "ui/render";
import type { Book } from "./data";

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
  return component((cx) => {
    const count = signal(book.likes);
    return (
      <li class={computed(() => (selected.value === book.id ? "book on" : "book"))}>
        <a href={`/books/${book.id}`}>{book.title}</a>
        <span class="author">
          {book.author}, {book.year}
        </span>
        <button
          class="like"
          onClick={() => {
            count.value += 1;
          }}
        >
          ♥ {count}
        </button>
      </li>
    );
  });
}

export function pageA(books: Book[]): string {
  return renderNow(<Shelf books={signal(books)} selected={signal(0)} />, new Cx());
}
