// Node reference for variadic_tuple_union.velt (types erased).
class Box {
  constructor(v) {
    this.v = v;
  }
}

function describe(t) {
  return t[0] + "/" + t.length;
}

function both(u) {
  return describe(u);
}

function uses(t) {
  const out = [];
  out.push(t[0]);
  const f = () => t[0] + "!";
  const o = { k: t[0] };
  return `${t[0].toUpperCase()}|${f()}|${o.k}|${out[0]}|${t[0] === "b"}|${t.length}`;
}

function three(u) {
  return uses(u);
}

function edit(t) {
  t[0] = t[0] + "+";
  t[0] += "=";
  t[1].push(t.length);
  t[2].x = t[2].x * 10;
  t[3].v += 1;
  return `${t[0]} ${t[1].join(",")} ${t[2].x} ${t[3].v}`;
}

function ends(t) {
  return t[0] + ":" + t.length;
}

function fwd(t) {
  return describe(t);
}

function next() {
  return 7;
}

function setv(t) {
  t[1].v = next();
  t[1].v += next();
  return t[1].v;
}

function own(t) {
  const x = t[0];
  return x;
}

async function later(t) {
  const x = t[0];
  return (await x) + t.length;
}

class Holder {
  constructor(t) {
    this.t = t;
  }
  head() {
    this.t[0] = this.t[0] + ".";
    return this.t[0] + this.t.length;
  }
}

const s2 = ["s", 1];
const l3 = ["l", 1, 2];
console.log(both(s2), both(l3));

const a1 = ["a"];
const b2 = ["b", true];
const c4 = ["c", 1, 2, 3];
console.log(three(a1));
console.log(three(b2));
console.log(three(c4));

const e1 = ["e", [1], { x: 2 }, new Box(3)];
const e2 = ["f", [], { x: 4 }, new Box(5), "z"];
console.log(edit(e1), edit(e1));
console.log(edit(e2));
console.log(e1[0], e1[1].length, e1[2].x, e1[3].v);

const m2 = ["m", true];
const m3 = ["n", 1, true];
console.log(ends(m2), ends(m3));
console.log(fwd(s2), fwd(l3));

const sb = ["s", new Box(1)];
console.log(setv(sb), sb[1].v);
const ow = [["o", "w"], 1];
console.log(own(ow).join("+"), ow[0].length);
const h = new Holder(s2);
console.log(h.head(), h.head());

function tagged(t) {
  return (t[0] === true ? 10 : 20) + t.length;
}
function same(u) {
  return tagged(u);
}
const ts1 = ["s", 1];
const tb2 = [true, 2];
console.log(same(ts1), same(tb2));

async function main() {
  const pr = [Promise.resolve(40), "p"];
  console.log(await later(pr));
}
main();
