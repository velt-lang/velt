// The framework's half for any renderer: it knows cells' changes, order and lifetimes, and what a
// table of holes is. What an element or a text is, only the renderer `r` knows, which each instance has.
import { mark } from "./live.js";
export { mark };
export const TEXT = 0, ATTR = 1, EVENT = 2, ONE = 3, LIST = 4, CHILD = 5;

/** `shape`: [tag, fixed attributes, …children], a text, or 0 for a place that is filled; a part without an element is 0 alone. */
export const part = (shape, init, ...holes) => ({ shape, init, holes, made: null });
/** JSX given to another component. Its writer's changes reach it wherever it stands. */
export const piece = (writer, def) => ({ writer, def });

const instance = (r) => {
  const it = { r, changed: 0, ended: false, depth: 0, def: null, at: null, el: null, pieces: null, patch: null };
  it.patch = (bits) => {
    fill(it.def, it.at, it, null, bits);
    if (it.pieces !== null) for (const p of it.pieces) fill(p.shown.def, p.at, it, p.own, bits & ~1);
  };
  return it;
};

/** `at`: the place it stands before, if any. */
export function make(def, r, at, ...props) {
  const it = instance(r);
  it.def = def;
  it.depth = depth++;
  def.init?.(it, ...props);
  it.el = r.make(def);
  if (at !== null) r.before(at, it.el);
  it.at = show(def, it.el, it, null);
  depth--;
  return it;
}
let depth = 0;

function show(def, el, it, own) {
  const { r } = it, { holes } = def, at = new Array(holes.length);
  for (let i = 0; i < holes.length; i++) {
    const h = holes[i], way = h[1];
    let n = el;
    for (let k = 0; k < way.length; k++) {
      n = r.first(n);
      for (let j = way.charCodeAt(k) - 48; j > 0; j--) n = r.next(n);
    }
    at[i] = h[0] === ONE || h[0] === CHILD ? { end: n, shown: null, own: null, el: null, at: null, it: null } : h[0] === LIST ? { end: n, rows: [] } : n;
    if (h[0] === EVENT) r.on(n, h[4], (e) => h[3](it, e, own));
  }
  fill(def, at, it, own, -1);
  return at;
}

export function fill({ holes }, at, it, own, bits) {
  const { r } = it;
  for (let i = 0; i < holes.length; i++) {
    const h = holes[i];
    if ((h[2] & bits) === 0) continue;
    const n = at[i], v = h[3](it, own);
    switch (h[0]) {
      case TEXT: r.text(n, v); break;
      case ATTR: r.set(n, h[4], v); break;
      case ONE: one(r, n, v, h[4]?.(it, own)); break;
      case LIST: list(r, n, v, h, it, bits); break;
      case CHILD: child(r, n, v, h[4]); break;
    }
  }
}

/** One of several contents, or none. `value` is what a slot gives to it. */
function one(r, place, p, value) {
  if (place.shown === p) {
    if (p !== null && value !== place.own.item) {
      place.own.item = value;
      fill(p.def, place.at, p.writer, place.own, 1);
    }
    return;
  }
  if (place.shown !== null) {
    place.shown.writer.pieces.delete(place);
    gone(r, place.shown.def, place.at, place.el);
  }
  place.shown = p;
  if (p === null) return;
  place.own = { item: value };
  // A page's part in a terminal's component would be a mistake: the renderer is the writer's.
  place.el = p.writer.r.make(p.def);
  r.before(place.end, place.el);
  place.at = show(p.def, place.el, p.writer, place.own);
  (p.writer.pieces ??= new Set()).add(place);
}

/** Takes a part away: one without an element is what its place shows, too. */
function gone(r, def, at, el) {
  if (def.shape === 0) {
    const place = at[0];
    if (place.it !== null) gone(r, place.it.def, place.it.at, place.it.el);
    else if (place.shown !== null) gone(r, place.shown.def, place.at, place.el);
  }
  r.remove(el);
}

function child(r, place, props, def) {
  if (place.it === null) {
    place.it = make(def, r, place.end, ...props);
    place.own = props;
    return;
  }
  let bits = 0;
  for (let i = 0; i < props.length; i++) if (props[i] !== place.own[i]) bits |= 1 << i;
  if (bits === 0) return;
  place.own = props;
  def.given(place.it, ...props);
  mark(place.it, bits);
}

function list(r, place, items, h, it, bits) {
  const def = h[5], keyOf = h[4], old = new Map(place.rows.map((x) => [x.key, x]));
  const next = items.map((item) => {
    const key = keyOf(item);
    let row = old.get(key);
    if (row === undefined) {
      row = { key, item, el: r.make(def), at: null, changed: 0, ended: false, depth: 9, patch: null };
      const x = row;
      x.patch = (b) => fill(def, x.at, it, x, b);
      def.init?.(x, item);
      x.at = show(def, x.el, it, x);
    } else {
      old.delete(key);
      const b = (row.item !== item ? 1 : 0) | (bits & ~1);
      row.item = item;
      if (b !== 0) fill(def, row.at, it, row, b);
    }
    return row;
  });
  for (const row of old.values()) (row.ended = true), r.remove(row.el);
  let same = place.rows.length === next.length;
  for (let i = 0; same && i < next.length; i++) same = place.rows[i] === next[i];
  if (!same) for (const row of next) r.before(place.end, row.el);
  place.rows = next;
}
