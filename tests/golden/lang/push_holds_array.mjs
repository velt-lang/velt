// `push` of several items, or of a spread, goes to the array read before the items are evaluated,
// also when one of them puts another array in its place (#5506), as `unshift` and `splice` do.
class H {
  list = ["old"];
}

const h = new H();

function a() {
  h.list = ["new"];
  return "a";
}

function b() {
  return "b";
}

let first = h.list;
h.list.push(a(), b());
console.log("push2", first.join(), h.list.join());
h.list = ["old"];
first = h.list;
h.list.push(a());
console.log("push1", first.join(), h.list.join());
h.list = ["old"];
first = h.list;
h.list.push(b(), ...[a(), "x"]);
console.log("spread", first.join(), h.list.join());
h.list = ["old"];
first = h.list;
h.list.push(...[a(), "x"]);
console.log("spread1", first.join(), h.list.join());
h.list = ["old"];
first = h.list;
h.list.unshift(a(), b());
console.log("unshift", first.join(), h.list.join());
h.list = ["old"];
first = h.list;
h.list.splice(0, 0, a(), b());
console.log("splice", first.join(), h.list.join());
let cap = ["old"];

function ca() {
  cap = ["new"];
  return "a";
}

first = cap;
cap.push(ca(), b());
console.log("captured", first.join(), cap.join());
first = cap;
cap.push(ca());
console.log("captured1", first.join(), cap.join());
const rec = { k: ["old"] };

function ra() {
  rec["k"] = ["new"];
  return "a";
}

first = rec["k"];
rec["k"].push(ra(), b());
console.log("record", first.join(), rec["k"].join());
const nest = [["old"]];

function na() {
  nest[0] = ["new"];
  return "a";
}

first = nest[0];
nest[0].push(na(), b());
console.log("nested", first.join(), nest[0].join());

class Path {
  points = [];
  grown = 0;
  reset() {
    this.points = [100];
    return 1;
  }
  line(x, y) {
    return this.points.push(x, y, x + y);
  }
  swap() {
    return this.points.push(this.reset(), 2);
  }
  grow() {
    this.points.push(0);
    this.grown++;
    return 7;
  }
}

const p = new Path();
console.log("length", p.line(1, 2), p.points.join());
const before = p.points;
console.log("length", p.swap(), before.join(), p.points.join());
console.log("same array", p.points.push(p.grow(), 8), p.points.join(), p.grown);

let maybe = ["old"];

function drop() {
  maybe = undefined;
  return "a";
}

const kept = maybe;
maybe .push(drop(), "b");
console.log("undefined", kept.join(), maybe === undefined);

// An item that takes the array away, or cuts it off, without a call of the program's.
const rows = [["r0"], ["r1"]];
const last = rows[1];
rows[1].push(String(rows.pop() .length), "x");
console.log("pop", last.join(), JSON.stringify(rows));
const deep = [["d0"], ["d1"]];
const d1 = deep[1];
deep[1].push(deep.pop() [0], String(deep.push(["other"])));
console.log("pop and push", d1.join(), JSON.stringify(deep));
const cut = [["c0"], ["c1"]];
const c1 = cut[1];
cut[1].push(String((cut.length = 1)), "x");
console.log("length", c1.join(), JSON.stringify(cut));

// The text of an object, whose `toString` puts another array there.
class A {
  toString() {
    h.list = ["new"];
    return "a";
  }
}

class B {
  toString() {
    h.list = ["new"];
    return "b";
  }
}

function pick(n) {
  return n > 0 ? new A() : new B();
}

function texts(name, f) {
  h.list = ["old"];
  const before = h.list;
  f();
  console.log(name, before.join(), h.list.join());
}

function generic (v) {
  h.list.push(`${v}`, "x");
}

const either = pick(1);
const none = pick(1) instanceof A ? new A() : null;
texts("union", () => h.list.push(`${either}`, "x"));
texts("union +", () => h.list.push("" + either, "x"));
texts("nullable", () => h.list.push(`${none}`, "x"));
texts("array", () => h.list.push(String([new A()]), "x"));
texts("generic", () => generic(new A()));
texts("generic union", () => generic (new B()));
texts("generic number", () => generic(5));

// A parameter that only its own function assigns.
function param(xs) {
  xs.push(a(), ((xs = ["mine"]), "z"));
  return xs.join();
}

function plainParam(xs) {
  xs.push(a(), "z");
}

texts("parameter", () => {
  console.log("in", param(h.list));
});
texts("parameter kept", () => plainParam(h.list));

async function later() {
  const mine = h.list;
  h.list.push(
    await Promise.resolve("p").then((v) => {
      h.list = ["async"];
      return v;
    }),
    "q",
  );
  console.log("await", mine.join(), h.list.join());
}

h.list = ["old"];
await later();
