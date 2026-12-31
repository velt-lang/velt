// Model B as one writes it, with the library's blocks (../b): the source that direct.js and
// lazy.js are written from.
import { component, mount, signal, type Signal } from "ui";
import type { Book, Page } from "./data";

const Row = component<{ book: Book; selected: boolean }>((props) => {
  const count = signal(props.book.likes);
  return () => (
    <li class={props.selected ? "book on" : "book"}>
      <a href={`/books/${props.book.id}`}>{props.book.title}</a>
      <span class="author">
        {props.book.author}, {props.book.year}
      </span>
      <button class="like" onClick={() => { count.value += 1; }}>
        ♥ {count.value}
      </button>
    </li>
  );
});

const Shelf = component<{ books: Signal<Book[]>; selected: Signal<number> }>((props) => {
  const filter = signal("");
  return () => {
    const q = filter.value.toLowerCase();
    const shown = props.books.value.filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(q));
    return (
      <>
        <p>
          <input class="filter" model={filter} />
          <span class="count">
            {shown.length} of {props.books.value.length}
          </span>
        </p>
        <ul class="books">
          {shown.map((b) => <Row key={b.id} book={b} selected={b.id === props.selected.value} />)}
        </ul>
      </>
    );
  };
});

let books: Signal<Book[]>, selected: Signal<number>, at: HTMLElement;
function start(root: HTMLElement, list: Book[], take: boolean): void {
  at = root;
  books = signal(list);
  selected = signal(0);
  mount(component(() => () => <Shelf books={books} selected={selected} />), root, take);
}
(globalThis as any).page = {
  mount: (root, list) => start(root, list, false),
  hydrate: (root, list) => start(root, list, true),
  setBooks: (change) => { books.value = change(books.peek()); },
  select: (id) => { selected.value = id; },
  unmount: () => { at.textContent = ""; },
} satisfies Page;
