// Solid as one writes it; TUNED: what never changes is taken out of the props first, and the
// selected row goes through createSelector.
import { createMemo, createSelector, createSignal, For } from "solid-js";
import { hydrate, render } from "solid-js/web";
import type { Book, Page } from "./data";
declare const TUNED: boolean;

let setBooks: (f: (b: Book[]) => Book[]) => void, select: (id: number) => void;

export function Shelf(props: { books: Book[] }) {
  const [books, set] = createSignal(props.books);
  const [selected, setSelected] = createSignal(0);
  setBooks = set;
  select = setSelected;
  const [filter, setFilter] = createSignal("");
  const shown = createMemo(() => {
    const q = filter().toLowerCase();
    return books().filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(q));
  });
  const is = TUNED ? createSelector(selected) : (id: number) => id === selected();
  return (
    <>
      <p>
        <input class="filter" value={filter()} onInput={(e) => setFilter(e.currentTarget.value)} />
        <span class="count">
          {shown().length} of {books().length}
        </span>
      </p>
      <ul class="books">
        <For each={shown()}>{(b) => (TUNED ? <Fixed book={b} selected={is(b.id)} /> : <Row book={b} selected={is(b.id)} />)}</For>
      </ul>
    </>
  );
}

function Row(props: { book: Book; selected: boolean }) {
  const [count, setCount] = createSignal(props.book.likes);
  return (
    <li class={props.selected ? "book on" : "book"}>
      <a href={`/books/${props.book.id}`}>{props.book.title}</a>
      <span class="author">
        {props.book.author}, {props.book.year}
      </span>
      <button class="like" onClick={() => setCount(count() + 1)}>
        ♥ {count()}
      </button>
    </li>
  );
}

function Fixed(props: { book: Book; selected: boolean }) {
  const { id, title, author, year, likes } = props.book;
  const href = `/books/${id}`;
  const [count, setCount] = createSignal(likes);
  return (
    <li class={props.selected ? "book on" : "book"}>
      <a href={href}>{title}</a>
      <span class="author">
        {author}, {year}
      </span>
      <button class="like" onClick={() => setCount(count() + 1)}>
        ♥ {count()}
      </button>
    </li>
  );
}

let end: () => void;
if (typeof document !== "undefined") {
  (globalThis as any).page = {
    mount: (root, list) => (end = render(() => <Shelf books={list} />, root)),
    hydrate: (root, list) => (end = hydrate(() => <Shelf books={list} />, root)),
    setBooks: (f) => setBooks(f),
    select: (id) => select(id),
    unmount: () => end(),
  } satisfies Page;
}
