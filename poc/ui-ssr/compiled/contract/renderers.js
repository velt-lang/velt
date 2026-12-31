// Two renderers for loop.js. Each is a handful of functions; neither knows a framework.

/** A page. Constant parts are made once and cloned. */
export const page = {
  make(def) {
    return (def.made ??= build(def.shape)).cloneNode(true);
  },
  first: (n) => n.firstChild,
  next: (n) => n.nextSibling,
  text(n, v) { const s = String(v); if (n.data !== s) n.data = s; },
  set(n, name, v) { if (n.getAttribute(name) !== v) n.setAttribute(name, v); },
  on: (n, name, f) => n.addEventListener(name, f),
  before: (mark, n) => mark.parentNode.insertBefore(n, mark),
  remove: (n) => n.parentNode.removeChild(n),
};
function build(shape) {
  if (shape === 0) return document.createComment("");
  if (typeof shape === "string") return document.createTextNode(shape);
  const [tag, fixed, ...children] = shape, el = document.createElement(tag);
  for (const name in fixed) el.setAttribute(name, fixed[name]);
  el.append(...children.map(build));
  return el;
}

/** Lines of a terminal: `<col>` is one line for each child, `<row>` puts them side by side, `<key>` can be chosen. */
class Cell {
  up = null; kids = []; on = null;
  constructor(tag, value) { this.tag = tag; this.value = value; }
}
const put = (up, at, n) => { up.kids.splice(at, 0, n); n.up = up; };
export const lines = {
  make: (def) => cells(def.shape),
  first: (n) => n.kids[0],
  next: (n) => n.up.kids[n.up.kids.indexOf(n) + 1],
  text(n, v) { n.value = String(v); },
  set(n, name, v) { n.value = { ...n.value, [name]: v }; },
  on(n, name, f) { (n.on ??= {})[name] = f; },
  before(mark, n) {
    if (n.up !== null) lines.remove(n);
    put(mark.up, mark.up.kids.indexOf(mark), n);
  },
  remove(n) { n.up.kids.splice(n.up.kids.indexOf(n), 1); n.up = null; },
};
function cells(shape) {
  if (shape === 0) return new Cell("mark", null);
  if (typeof shape === "string") return new Cell("text", shape);
  const [tag, fixed, ...children] = shape, n = new Cell(tag, fixed);
  for (const c of children) put(n, n.kids.length, cells(c));
  return n;
}
/** What a terminal would show. */
export function printed(n) {
  if (n.tag === "text") return n.value;
  const parts = n.kids.filter((k) => k.tag !== "mark").map(printed);
  const s = parts.join(n.tag === "col" ? "\n" : "");
  return n.tag === "key" ? `[${s}]` : n.value?.bold ? `*${s}*` : s;
}
export const root = (el) => { const n = new Cell("col", {}); put(n, 0, el); return n; };
/** Presses the key that says `label`. */
export function press(n, label) {
  if (n.tag === "key" && printed(n) === `[${label}]`) return n.on.press(), true;
  return n.kids.some((k) => press(k, label));
}
