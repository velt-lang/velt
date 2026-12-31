// By hand, what the compiler would write for model B (list.tsx): every signal's reads and writes
// are known, so signals are fields and an update is a call. Each row is set up when it is shown.
import { each, mark, template } from "./rt.js";

const rowT = template('<li class="book"><a> </a><span class="author"> </span><button class="like"> </button></li>');
class Row {
  changed = 0;
  ended = false;
  constructor(book, selected, el) {
    this.key = book.id;
    this.book = book;
    this.selected = selected;
    this.count = book.likes; // const count = signal(props.book.likes)
    this.el = el;
    this.text = null; // of the button
    el.$row = this;
  }
  patch(c) {
    if (c & 1) this.text.data = `♥ ${this.count}`;
  }
}
function makeRow(book, selected) {
  const el = rowT.cloneNode(true), a = el.firstChild, span = a.nextSibling;
  const row = new Row(book, selected, el);
  if (selected) el.className = "book on";
  a.href = `/books/${book.id}`;
  a.firstChild.data = book.title;
  span.firstChild.data = `${book.author}, ${book.year}`;
  (row.text = span.nextSibling.firstChild).data = `♥ ${book.likes}`;
  return row;
}
function takeRow(book, el) {
  const row = new Row(book, false, el);
  row.text = el.lastChild.firstChild;
  return row;
}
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
  rows = [];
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
  patch(c) {
    if (c & SELECTED) {
      const was = this.was, now = (this.was = this.selected);
      for (const r of this.rows) {
        if (r.key === was || r.key === now) {
          const on = r.key === now;
          if (on !== r.selected) (r.selected = on), (r.el.className = on ? "book on" : "book");
        }
      }
    }
    if (c & (BOOKS | FILTER)) {
      const shown = this.shown(), text = `${shown.length} of ${this.books.length}`;
      if (this.text.data !== text) this.text.data = text;
      this.rows = each(this.ul, this.rows, shown, (b) => b.id, (b) => makeRow(b, b.id === this.selected), updateRow);
    }
  }
}

let shelf, at;
document.addEventListener("click", (e) => {
  for (let n = e.target, button = null; n !== null; n = n.parentNode) {
    if (n.className === "like") button = n;
    const row = n.$row;
    if (row !== undefined) {
      if (button !== null) (row.count += 1), mark(row, 1);
      return;
    }
  }
});
globalThis.page = {
  mount(root, books) {
    at = root;
    const f = shelfT.cloneNode(true);
    shelf = new Shelf(books, f);
    const shown = shelf.shown();
    shelf.text.data = `${shown.length} of ${books.length}`;
    for (const b of shown) {
      const row = makeRow(b, b.id === shelf.selected);
      shelf.rows.push(row);
      shelf.ul.appendChild(row.el);
    }
    root.append(...f.childNodes);
  },
  hydrate(root, books) {
    at = root;
    shelf = new Shelf(books, root);
    let li = shelf.ul.firstChild;
    for (const b of shelf.shown()) shelf.rows.push(takeRow(b, li)), (li = li.nextSibling);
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
