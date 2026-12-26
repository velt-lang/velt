// `...rest` of a view that names every property of its type: the rest has the object's other keys
// (#6237), its type none. The Node twin of any_view_rest_all.velt.

const s = { a: 2, b: 1, c: "c", d: [1, 2] };
const { a, c, ...rest } = s;
console.log(rest, a, c);
console.log(Object.keys(rest).join(), JSON.stringify(rest), "b" in rest);
for (const k in rest) {
  console.log(k);
}

const { a: x, ...more } = s;
console.log({ ...more, z: 1 }, { z: 1, ...more, b: 3 }, x);
const copy = { ...more };
console.log(copy, [more, copy].length, { inner: more });

// None left.
const bare = { a: 2, c: "only" };
const { a: y, c: w, ...none } = bare;
console.log(none, { ...none, q: 1 }, { ...none }, Object.keys(none).length, JSON.stringify(none), y, w);

// A parameter, in a loop, and through another function.
function shown({ a: n, ...others }) {
  return `${n} ${JSON.stringify(others)} ${Object.keys({ ...others }).length}`;
}
const list = [s, bare, { a: 7 }];
for (const o of list) {
  console.log(shown(o));
}

// A plain object's rest has none.
const plain = { a: 1 };
const { a: p, ...nothing } = plain;
console.log(p, nothing, { ...nothing, k: 1 });
const empty = {};
console.log(empty, { ...empty }, Object.keys(empty).length);

// Deep in another object: cut where Node cuts it, an empty one never.
console.log({ i: { j: { k: more } } }, { i: { j: { k: none } } });

// One of its keys read back, and a source that may be missing.
const again = { ...more };
console.log(again.b, again.d.length);
