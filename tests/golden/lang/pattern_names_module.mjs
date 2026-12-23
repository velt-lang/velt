// A name a pattern binds holds the value it was given: a module value changed afterwards, here or
// in a function called meanwhile, does not change it. The texts and arrays are made at run time.
const filler = [];
function fill() {
  for (let i = 0; i < 400; i++) filler.push("filler".repeat((i % 12) + 1) + i);
}
fill();
const made = (s) => s + " text, made while the program runs " + filler.length;

class Part {
  name;
  tags;
  constructor(s) {
    this.name = made(s);
    this.tags = [made(s + " tag")];
  }
}
class Holder {
  name = made("old");
  list = [made("old item"), made("second item")];
  rows = [[made("row")], [made("other row")]];
  part = new Part("old part");
  parts = [new Part("first"), new Part("second")];
  maybe = made("maybe");
}
const h = new Holder();
const literal = { name: made("old"), list: [made("old item")], deep: { name: made("deep") } };
const items = [made("item")];
let kept = new Holder();

function replace() {
  h.name = made("new");
  h.list = [made("new item")];
  h.rows = [[made("new row")]];
  h.part = new Part("new part");
  h.parts = [new Part("new")];
  h.maybe = undefined;
  literal.name = made("new");
  literal.list = [];
  literal.deep = { name: made("new deep") };
  items[0] = made("new");
  kept = new Holder();
  kept.name = made("new");
  fill();
  return "replaced";
}
function reset() {
  const n = new Holder();
  h.name = n.name;
  h.list = n.list;
  h.rows = n.rows;
  h.part = n.part;
  h.parts = n.parts;
  h.maybe = n.maybe;
  literal.name = made("old");
  literal.list = [made("old item")];
  literal.deep = { name: made("deep") };
  items[0] = made("item");
}
function show(label, ...texts) {
  console.log(label, texts.map((t) => t.replace(/ text, made while the program runs \d+/g, "")).join(" | "));
}

function object() {
  const { name, list, part } = h;
  replace();
  show("object", name, list.join(), part.name, part.tags.join());
}
function renamed() {
  const { name: n, list: l } = h;
  replace();
  show("renamed", n, l.join());
}
function mutable() {
  let { name, list } = h;
  replace();
  show("let", name, list.join());
  name = "other";
  list = [];
  show("let", name, list.join());
}
function nested() {
  const { part: { name, tags: [tag] }, rows: [[cell], row], parts: [, { name: second }] } = h;
  replace();
  show("nested", name, tag, cell, row.join(), second);
}
function defaults() {
  const { maybe = "none", name = "none" } = h;
  replace();
  const { maybe: gone = "none" } = h;
  show("defaults", maybe, name, gone);
}
function rest() {
  const { name, ...others } = h;
  const { list: [first, ...more] } = h;
  replace();
  show("rest", name, others.list.join(), others.part.name, first, more.join());
}
function array() {
  const [item] = items;
  const [row] = h.rows;
  h.rows[0] = [made("replaced row")];
  replace();
  show("array", item, row.join());
}
function shortened() {
  const [a, b] = h.list;
  h.list.length = 0;
  fill();
  show("shortened", a, b);
}
function pushed() {
  const { list } = h;
  list.push(replace(), "last");
  const { parts: [p] } = h;
  p.tags.push(replace(), "last");
  show("pushed", list.join(), p.tags.join());
}
function fromLiteral() {
  const { name, list, deep: { name: deep } } = literal;
  replace();
  show("literal", name, list.join(), deep);
}
function fromLet() {
  const { name, list } = kept;
  replace();
  show("module let", name, list.join());
}
const arrow = () => {
  const { name } = h;
  replace();
  show("arrow", name);
};
class Reader {
  read() {
    const { list } = h;
    replace();
    show("method", list.join());
  }
}
function* steps() {
  const { name, list } = h;
  yield 1;
  show("generator", name, list.join());
}
function loop() {
  for (let i = 0; i < 2; i++) {
    const { name, list: [first] } = h;
    replace();
    show("loop", name, first);
  }
  for (const { name, tags } of h.parts) {
    replace();
    show("for of", name, tags.join());
  }
}
async function later() {
  const { name, part } = h;
  await Promise.resolve(0);
  replace();
  await Promise.resolve(0);
  show("async", name, part.name);
}
// Written in place: the name and the module value are one array.
function same() {
  const { list } = h;
  list.push("a");
  h.list[0] = "b";
  show("same array", list.join(), h.list.join());
}

for (const f of [object, renamed, mutable, nested, defaults, rest, array, shortened, pushed, fromLiteral, fromLet, arrow, loop, same]) {
  reset();
  f();
}
reset();
new Reader().read();
reset();
for (const _ of steps()) replace();

reset();
const { name: top, list: topList } = h;
const [topItem] = items;
replace();
show("module level", top, topList.join(), topItem);

reset();
await later();
