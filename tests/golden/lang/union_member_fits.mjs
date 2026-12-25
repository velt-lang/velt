// Node twin of union_member_fits.velt: the same program with its types removed.
// A value of a union asserted to a member it isn't held as, which it fits all the same: Node
// reads the one value (#5341). A tuple and an array as a wider read-only array and as an
// `Iterable`, a `Map` and an array behind an `Iterable`, and both as a recursive union.

function tuples() {
  const e = [1, "t"];
  const v = [e];
  const w = v[0];
  console.log(w.length, w[1], (w) === (e));
  e[1] = "later";
  console.log(w[1]);
  const i = [e];
  console.log([...(i[0])].join());
}

function kept(u) {
  const w = u;
  return w.length;
}

function maybe(u) {
  const w = u;
  return w?.length;
}

function maps() {
  const a = new Map([["a", 1]]);
  const v = [a];
  console.log([...(v[0])][0][0], v[0] === a, v.indexOf(a));
}

function sum(v) {
  let s = 0;
  for (const [k, n] of v) s += k.length + n;
  return s;
}

function* pairs() {
  yield ["ab", 3];
  yield ["c", 4];
}

function wider() {
  const e = [1, 2];
  const v = [e];
  console.log([...(v[0])].join("+"));
  const direct = e;
  e.push(3);
  console.log([...direct].length);
}

function json() {
  const e = [1, 2];
  const v = [e];
  const j = v[0];
  console.log(JSON.stringify(j), (j) === (e));
  e.push(3);
  console.log(JSON.stringify(j));
  const p = [["a", 1]];
  const w = [p];
  console.log(JSON.stringify(w[0]));
}

function size (u) {
  return (u).length;
}

async function get(b) {
  await Promise.resolve();
  return b.v;
}

async function len(b) {
  const o = b.o;
  if (o === undefined) return -1;
  await Promise.resolve();
  return (o).length;
}

tuples();
const t = [1, "t"];
console.log(kept(t), kept(["x", 2, 3]), maybe(t), maybe(undefined));
maps();
const list = [["z", 1]];
console.log(sum(new Map([["a", 1]])), sum(list), sum(pairs()));
wider();
json();
console.log(size (t));
console.log(JSON.stringify(await get({ v: [1, 2] })), await len({ v: 1 }), await len({ v: "x", o: t }));
