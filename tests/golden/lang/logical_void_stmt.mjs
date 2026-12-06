let calls = 0;

function note(s) {
  calls++;
  console.log(s);
}

function count(s) {
  calls++;
  console.log(s);
  return s.length;
}

function maybe(i) {
  return i > 0 ? "v" + i : undefined;
}

function yes(s) {
  console.log("test " + s);
  return true;
}

function no(s) {
  console.log("test " + s);
  return false;
}

async function later(b) {
  return b;
}

function each(xs, f) {
  for (const x of xs) {
    f(x);
  }
}

class Cell {
  v = 1;
}

let reads = 0;

function num() {
  reads++;
  return 0;
}

function cell() {
  reads++;
  return new Cell();
}

function text() {
  reads++;
  return "";
}

function neverNull() {
  num() ?? note("number (not printed)");
  cell() ?? note("class (not printed)");
  text() ?? note("empty string (not printed)");
  const zero = 0;
  zero ?? note("any zero (not printed)");
  console.log("reads", reads);
}

function mixed(n, s, c) {
  n ?? note("mixed number");
  s ?? note("mixed string");
  const inner = (k) => {
    k ?? note("closure cell");
    n ?? note("closure number");
  };
  inner(c ?? undefined);
  c ?? note("mixed cell");
}

async function run() {
  (await later(true)) && note("after await, and");
  (await later(false)) || note("after await, or");
  const flag = await later(true);
  flag && note("flag set");
  flag || note("never");
}

function main() {
  let i = 1;
  i > 0 && note("and");
  i > 0 || note("or (not printed)");
  i < 0 || note("or");
  i < 0 && note("and (not printed)");
  const s = "text";
  const empty = "";
  s && note("non-empty string");
  empty && note("empty string (not printed)");
  empty || note("empty string, or");
  i && note("non-zero number");
  const m = maybe(0);
  const k = maybe(2);
  m ?? note("nullish");
  k ?? note("not nullish (not printed)");
  const n = i > 5 ? i : null;
  n ?? note("null number");
  k && note("narrowed " + k.length);
  m != undefined && note("never " + m.length);
  yes("a") && yes("b") && note("both");
  no("c") || no("d") || note("neither");
  yes("e") || note("short-circuited (not printed)");
  no("f") && note("short-circuited (not printed)");
  (i > 0 && note("in parentheses"));
  i > 0 && (i < 10 && note("nested"));
  let set = 0;
  i > 0 && (set = 5);
  i < 0 || set++;
  i > 0 && count("value dropped");
  console.log(set);
  each([1, 2, 3], (x) => x % 2 == 1 && note("odd " + x));
  each([1, 2, 3], (x) => x % 2 == 1 || note("even " + x));
  each([0, 1], (x) => {
    x > 0 && note("block body " + x);
  });
  for (let j = 0; j < 3; j++) {
    j == 1 || note("loop " + j);
  }
  neverNull();
  mixed(null, "s", null);
  mixed(4, undefined, new Cell());
  run().then(() => console.log("calls", calls));
}

main();
