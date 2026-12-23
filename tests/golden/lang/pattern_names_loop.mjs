// The names a loop's pattern binds, and those with a default, hold the value they were given,
// also where the element is written through another name, a function, or another array.
const filler = [];
function fill() {
  for (let i = 0; i < 400; i++) filler.push("filler".repeat((i % 12) + 1) + i);
}
fill();
const made = (s) => s + " text, made while the program runs " + filler.length;
function show(label, ...texts) {
  console.log(label, texts.map((t) => t.replace(/ text, made while the program runs \d+/g, "")).join(" | "));
}

                                                                     
class Node {
  name;
  tags;
  inner;
  constructor(s) {
    this.name = made(s);
    this.tags = [made(s + " tag")];
    this.inner = { a: made(s + " inner") };
  }
}
const item = (s) => ({ name: made(s), tags: [made(s + " tag")], inner: { a: made(s + " inner") } });
function change(it) {
  it.name = made("new");
  it.tags = [made("new tag")];
  it.inner = { a: made("new inner") };
  fill();
}
const top = [item("top")];

function otherLoop(xs) {
  for (const { name, tags, inner: { a } } of xs) {
    for (const it of xs) {
      it.name = made("new");
      it.tags = [made("new tag")];
      it.inner.a = made("new inner");
    }
    fill();
    show("another loop", name, tags.join(), a);
  }
}
function secondName() {
  const xs = [new Node("one"), new Node("two")];
  for (const { name, tags: [tag] } of xs) {
    const it = xs[0];
    it.name = made("new");
    it.tags[0] = made("new tag");
    fill();
    show("second name", name, tag);
  }
}
function called(xs) {
  for (const { name, inner } of xs) {
    change(xs[0]);
    show("called", name, inner.a);
  }
}
function found() {
  const xs = [item("one")];
  for (const { name } of xs) {
    const it = xs.find((x) => x.tags.length === 1);
    if (it !== undefined) change(it);
    show("found", name);
  }
}
function fromModule() {
  for (const { name, tags } of top) {
    change(top[0]);
    show("module", name, tags.join());
  }
}
function deeper() {
  const rows = [[item("cell")]];
  for (const [{ name }] of rows) {
    change(rows[0][0]);
    show("rows", name);
  }
  const pairs = [[1, item("pair")]];
  for (const [i, { name, tags: [tag] }] of pairs) {
    change(pairs[0][1]);
    show("pairs " + i, name, tag);
  }
  const boxes = [{ it: item("box") }];
  for (const { it: { name } } of boxes) {
    boxes[0].it = item("new");
    fill();
    show("boxes", name);
  }
}
function kept() {
  const xs = [item("kept"), item("kept too")];
  const out = [];
  for (const { name } of xs) out.push(() => name);
  for (const x of xs) change(x);
  return out;
}
function* each(xs) {
  for (const { name, tags } of xs) {
    yield tags.length;
    show("generator", name, tags.join());
  }
}
async function awaited(xs) {
  for (const { name, tags } of xs) {
    await Promise.resolve(0);
    show("await", name, tags.join());
  }
}
                                                     
function defaults(all) {
  const { title = "none" } = all[0];
  show("default of an element", title, String(all[0].title));
  const { title: second = "none", list = [] } = all[1];
  show("default", second, list.join());
  for (const { title: t = "none" } of all) {
    all[0].title = made("new");
    fill();
    show("default in a loop", t);
  }
}
function secondNameOfPart() {
  const s = { part: item("part"), n: 1 };
  const { part: { name, inner: { a } } } = s;
  const p = s.part;
  p.name = made("new");
  p.inner.a = made("new inner");
  fill();
  show("part", name, a);
}
// A constructor writes its fields again, once others know the object.
const known = [];
class Known {
  name;
  tags;
  constructor(s) {
    this.name = made(s);
    this.tags = [made(s + " tag")];
    known.push(this);
    for (const { name, tags } of known) {
      this.name = made("again");
      this.tags = [made("again tag")];
      fill();
      show("constructor", name, tags.join());
    }
  }
}
class Derived extends Known {
  extra = { a: made("extra") };
  constructor() {
    super("base");
    for (const { name } of known) {
      this.name = made("derived");
      fill();
      show("derived constructor", name);
    }
  }
}
// Arrows whose body is known: they write, or something they call does.
const rename = (it) => {
  it.name = made("arrow");
  it.tags = [];
  fill();
};
const twice = (it) => rename(it);
const down = (it, n) => (n > 0 ? up(it, n - 1) : rename(it));
function up(it, n) {
  down(it, n);
}
const run = (f, it) => f(it);
let seen = 0;
const read = (s) => (seen += s.length);
function arrows(xs) {
  const local = (it) => {
    it.name = made("local arrow");
    fill();
  };
  const writers = [
    ["reset", (ys) => { ys[0] = item("first"); }],
  ];
  writers[0][1](xs);
  for (const { name, tags } of xs) {
    twice(xs[0]);
    show("arrow", name, tags.join());
  }
  for (const { name } of xs) {
    local(xs[0]);
    show("local arrow", name);
  }
  for (const { name } of xs) {
    down(xs[0], 3);
    show("arrows calling each other", name);
  }
  for (const { name } of xs) {
    run(local, xs[0]);
    show("given an arrow", name);
  }
  for (const { name } of top) {
    [1].forEach(() => {
      top[0].name = made("inline arrow");
      fill();
    });
    show("inline arrow", name);
  }
  for (const { name } of xs) {
    show("only read", name, String(read(name) > 0));
  }
}
// What is read only, and what is written in place.
function total(xs) {
  let n = 0;
  for (const { name, tags } of xs) n += name.length + tags.length;
  return n;
}
function inPlace() {
  const xs = [item("place")];
  for (const { tags } of xs) {
    tags.push("a");
    xs[0].tags.push("b");
    show("in place", tags.join(), xs[0].tags.join());
  }
}

otherLoop([item("one"), item("two")]);
secondName();
called([new Node("one")]);
found();
fromModule();
deeper();
new Known("known");
known.length = 0;
new Derived();
arrows([item("first")]);
const functions = kept();
fill();
show("kept", ...functions.map((f) => f()));
const shared = [item("shared")];
for (const _ of each(shared)) change(shared[0]);
defaults([{ title: made("title") }, { list: [made("list")] }]);
secondNameOfPart();
console.log(total([{ name: "abc", tags: ["d"], inner: { a: "" } }]));
inPlace();
const late = [item("late")];
const done = awaited(late);
change(late[0]);
await done;
