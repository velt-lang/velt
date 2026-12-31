// By hand: the list page as a template and a table of holes for each component (contract/table.js).
import { ATTR, EVENT, LIST, make, mark, part, row, TEXT, VALUE } from "../contract/table.js";

const BOOKS = 2, FILTER = 4, SELECTED = 8, COUNT = 16;
const Row = part('<li class="book"><a> </a><span class="author"> </span><button class="like"> </button></li>',
  (r, b) => { r.count = b.likes; },
  [ATTR, "", 1 | SELECTED, (it, r) => (r.item.id === it.selected ? "book on" : "book"), "class"],
  [ATTR, "0", 1, (it, r) => `/books/${r.item.id}`, "href"],
  [TEXT, "00", 1, (it, r) => r.item.title],
  [TEXT, "10", 1, (it, r) => `${r.item.author}, ${r.item.year}`],
  [TEXT, "20", COUNT, (it, r) => `♥ ${r.count}`],
  [EVENT, "2", 0, (it, e, r) => { r.count += 1; mark(r, COUNT); }, "click"]);

const shown = (it) => {
  const q = it.filter.toLowerCase();
  return it.books.filter((b) => `${b.title} ${b.author}`.toLowerCase().includes(q));
};
const Shelf = part('<div><p><input class="filter"><span class="count"> </span></p><ul class="books"></ul></div>',
  (it, books) => { it.books = books; it.filter = ""; it.selected = 0; },
  [VALUE, "00", FILTER, (it) => it.filter],
  [EVENT, "00", 0, (it, e) => { const v = e.target.value; if (v !== it.filter) it.filter = v, mark(it, FILTER); }, "input"],
  // `shown` is one slice for the count and the list.
  [TEXT, "010", BOOKS | FILTER, (it) => { it.shown = shown(it); return `${it.shown.length} of ${it.books.length}`; }],
  [LIST, "1", BOOKS | FILTER | SELECTED, (it) => it.shown, (b) => b.id, Row]);

let shelf, at;
globalThis.page = {
  mount(root, books) {
    at = root;
    shelf = make(Shelf, null, false, books);
    root.append(...shelf.el.childNodes);
  },
  hydrate(root, books) {
    at = root;
    shelf = make(Shelf, root, true, books);
    shelf.shown = shown(shelf);
    let li = root.lastChild.firstChild;
    shelf.at[3].rows = shelf.shown.map((b) => {
      const r = row(Row, b, shelf, li, true);
      li = li.nextSibling;
      return r;
    });
  },
  setBooks(change) {
    shelf.books = change(shelf.books);
    mark(shelf, BOOKS);
  },
  select(id) {
    shelf.selected = id;
    mark(shelf, SELECTED);
  },
  unmount() {
    shelf.ended = true;
    at.textContent = "";
  },
};
