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
