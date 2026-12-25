// A record literal keeps its keys in a shape. A symbol written where the literal can't be seen (in
// a function the record is passed to, on a class field, on a copy) leaves it shaped, and every
// copy of it has the symbol key too: a spread alone, before and after other keys, into another
// record, a rest pattern's, `Object.assign`'s, and of a copy.
// Twin of record_shaped_symbols.velt.
const sy = Symbol("s");
const other = Symbol("other");

function tag(r, value) {
  r[sy] = value;
}

class Box {
  constructor(attrs) {
    this.attrs = attrs;
  }
  clone() {
    return new Box({ ...this.attrs });
  }
}

function copies(r) {
  const alone = { ...r };
  const first = { ...r, z: 1 };
  const last = { z: 1, ...r };
  const { a, ...rest } = r;
  const assigned = {};
  Object.assign(assigned, r);
  const into = { z: 1, y: 2, x: 3 };
  Object.assign(into, r);
  const twice = { ...alone, ...rest };
  console.log(alone[sy], first[sy], last[sy], a, rest[sy], assigned[sy], into[sy], twice[sy]);
  for (const c of [alone, last, rest, into]) {
    console.log(JSON.stringify(c), Object.getOwnPropertySymbols(c).length);
  }
  console.log(Object.getOwnPropertySymbols(first).length, Object.keys(first).join());
  // The copies are records of their own.
  alone[sy] = "changed";
  delete first[sy];
  console.log(r[sy], sy in first, sy in r);
}

function main() {
  const passed = { a: 1, b: 2, c: 3 };
  tag(passed, 7);
  copies(passed);

  const box = new Box({ a: "x", b: "y", c: "z" });
  box.attrs[sy] = 9;
  box.attrs[other] = [1, 2];
  console.log(box.clone().attrs[sy], box.clone().clone().attrs[other]);
  copies(box.attrs);

  // One key, and a symbol written on a copy only.
  const one = { a: 1 };
  const copy = { ...one };
  copy[sy] = 5;
  console.log({ ...copy }[sy], one[sy], { ...one }[sy]);
  copies(copy);

  // Two sources: the later one's symbol wins, and their other symbols are both there.
  const p = { a: 1, b: 2, c: 3 };
  const q = { d: 4, e: 5, f: 6 };
  tag(p, 1);
  tag(q, 2);
  p[other] = "p";
  const both = { ...p, ...q };
  console.log(both[sy], both[other], Object.keys(both).join());
}

main();
