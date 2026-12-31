// By hand, what the compiler would write for model B (list.tsx): every signal's reads and writes
// are known, so signals are fields and an update is a call. A row's setup only makes signals from
// values that never change, so nobody can tell when it runs: it runs at the row's first event.
import { each, mark, template } from "./rt.js";

const rowT = template('<li class="book"><a> </a><span class="author"> </span><button class="like"> </button></li>');
class Row {
  changed = 0;
  ended = false;
  constructor(book, el) {
    this.count = book.likes; // const count = signal(props.book.likes)
    this.text = el.lastChild.firstChild;
  }
  patch(c) {
    if (c & 1) this.text.data = `♥ ${this.count}`;
  }
}
function makeRow(book, selected) {
  const el = rowT.cloneNode(true), a = el.firstChild, span = a.nextSibling;
  if (selected) el.className = "book on";
  a.href = `/books/${book.id}`;
  a.firstChild.data = book.title;
  span.firstChild.data = `${book.author}, ${book.year}`;
  span.nextSibling.firstChild.data = `♥ ${book.likes}`;
  return el;
}
/** What the list knows of a row that is shown; `first` is the book its setup would have seen. */
const listed = (book, selected, el) => ({ key: book.id, book, first: book, selected, el });
/** The parent gave the row another object: the holes that read its fields, each on its own. */
function updateRow(row, book) {
  const was = row.book;
  if (was === book) return;
  row.book = book;
  const a = row.el.firstChild;
  if (was.title !== book.title) a.firstChild.data = book.title;
  if (was.author !== book.author || was.year !== book.year) a.nextSibling.firstChild.data = `${book.author}, ${book.year}`;
}

const shelfT = template('<div><p><input class="filter"><span class="count"> </span></p><ul class="books"></ul></div>');
const BOOKS = 1, FILTER = 2, SELECTED = 4;
class Shelf {
  changed = 0;
  ended = false;
  filter = "";
  selected = 0;
  was = 0; // the selected row the page shows
  rows = null; // made from `shown` and the page's elements when the list first changes
  constructor(books, root) {
    this.books = books;
    this.input = root.firstChild.firstChild;
    this.text = this.input.nextSibling.firstChild;
    this.ul = root.firstChild.nextSibling;
    this.input.addEventListener("input", () => {
      const v = this.input.value;
      if (v !== this.filter) (this.filter = v), mark(this, FILTER);
    });
  }
  // The statement before the return, and what reads it.
  shown() {
    const q = this.filter.toLowerCase();
    return this.books.filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(q));
  }
  list() {
    if (this.rows !== null) return this.rows;
    let li = this.ul.firstChild;
    return (this.rows = this.now.map((b) => {
      const row = listed(b, b.id === this.was, li);
      li = li.nextSibling;
      return row;
    }));
  }
  patch(c) {
    if (c & SELECTED) {
      const rows = this.list(), was = this.was, now = (this.was = this.selected);
      for (const r of rows) {
        if (r.key === was || r.key === now) {
          const on = r.key === now;
          if (on !== r.selected) (r.selected = on), (r.el.className = on ? "book on" : "book");
        }
      }
    }
    if (c & (BOOKS | FILTER)) {
      const shown = this.shown(), text = `${shown.length} of ${this.books.length}`;
      if (this.text.data !== text) this.text.data = text;
      this.rows = each(this.ul, this.list(), shown, (b) => b.id, (b) => listed(b, b.id === this.selected, makeRow(b, b.id === this.selected)), updateRow);
    }
  }
}

let shelf, at;
document.addEventListener("click", (e) => {
  for (let n = e.target, button = null; n !== null; n = n.parentNode) {
    if (n.className === "like") button = n;
    else if (n.parentNode === shelf.ul) {
      if (button === null) return;
      const row = (n.$row ??= new Row(bookOf(n), n));
      (row.count += 1), mark(row, 1);
      return;
    }
  }
});
function bookOf(li) {
  if (shelf.rows !== null) return shelf.rows.find((r) => r.el === li).first;
  let i = 0;
  while ((li = li.previousSibling) !== null) i++;
  return shelf.now[i];
}
globalThis.page = {
  mount(root, books) {
    at = root;
    const f = shelfT.cloneNode(true);
    shelf = new Shelf(books, f);
    const shown = (shelf.now = shelf.shown());
    shelf.text.data = `${shown.length} of ${books.length}`;
    for (const b of shown) {
      shelf.ul.appendChild(makeRow(b, b.id === shelf.selected));
    }
    root.append(...f.childNodes);
  },
  hydrate(root, books) {
    at = root;
    shelf = new Shelf(books, root);
    shelf.now = books; // the filter is "" while hydrating
  },
  setBooks(change) {
    shelf.books = change(shelf.books);
    mark(shelf, BOOKS);
  },
  select(id) {
    shelf.selected = id;
    mark(shelf, SELECTED);
  },
  unmount: () => ((shelf.ended = true), (at.textContent = "")),
};
