// A name a pattern binds into a local value or a parameter holds the value it was given, whatever
// writes the source afterwards: a field, an element, a shorter array, a function or a method.
const filler = [];
function fill() {
  for (let i = 0; i < 400; i++) filler.push("filler".repeat((i % 12) + 1) + i);
}
fill();
const made = (s) => s + " text, made while the program runs " + filler.length;
function show(label, ...texts) {
  console.log(label, texts.map((t) => t.replace(/ text, made while the program runs \d+/g, "")).join(" | "));
}

                                                                                                     
const state = () => ({
  rows: [[made("row")], [made("other")]],
  list: [made("item"), made("second")],
  inner: { name: made("inner") },
  pair: [made("left"), [made("right")]],
});

function element() {
  const s = state();
  const { rows: [row], list: [first] } = s;
  s.rows[0] = [made("new")];
  s.list[0] = made("new");
  fill();
  show("element", row.join(), first, s.rows[0].join(), s.list[0]);
}
function shifted() {
  const s = state();
  const { rows: [row], list: [, second] } = s;
  s.rows.shift();
  s.list.pop();
  fill();
  show("shifted", row.join(), second);
}
function nested() {
  const s = state();
  const { inner: { name }, pair: [left, right] } = s;
  s.inner.name = made("new");
  s.pair[0] = made("new");
  s.pair[1] = [];
  fill();
  show("nested", name, left, right.join());
}
function loop() {
  const s = state();
  for (let i = 0; i < 2; i++) {
    const { list: [first], inner: { name } } = s;
    s.list[0] = made("new " + i);
    s.inner.name = made("new " + i);
    fill();
    show("loop", first, name);
  }
}
function caught() {
  const s = state();
  try {
    const { rows: [row] } = s;
    s.rows = [];
    fill();
    show("try", row.join());
  } catch {
    show("caught");
  }
}
function clear(s) {
  s.rows = [];
  s.list.length = 0;
  s.inner = { name: made("new") };
  fill();
}
function called() {
  const s = state();
  const { rows: [row], list: [first], inner: { name } } = s;
  clear(s);
  show("called", row.join(), first, name);
}
function parameter(s) {
  const { rows: [row], inner: { name } } = s;
  clear(s);
  show("parameter", row.join(), name);
}
function elementsOf(rows) {
  const [a, b] = rows;
  rows.length = 0;
  fill();
  show("array", a.join(), b.join());
}
function throughClosure() {
  const s = state();
  const { rows: [row] } = s;
  const drop = () => { s.rows = []; fill(); };
  drop();
  show("closure", row.join());
}
class Box {
  rows = [[made("row")]];
  name = made("box");
  run() {
    const { rows: [row], name } = this;
    this.empty();
    show("this", row.join(), name);
  }
  empty() {
    this.rows.length = 0;
    this.name = made("new");
    fill();
  }
}
// A name changed through itself, and a swap.
function inPlace() {
  const s = state();
  const { rows: [row] } = s;
  row.push("a");
  s.rows[0].push("b");
  let [x, y] = s.list;
  [x, y] = [y, x];
  [s.list[0], s.list[1]] = [s.list[1], s.list[0]];
  show("in place", row.join(), s.rows[0].join(), x, y, s.list.join());
}

element();
shifted();
nested();
loop();
caught();
called();
parameter(state());
elementsOf([[made("a")], [made("b")]]);
throughClosure();
new Box().run();
inPlace();
