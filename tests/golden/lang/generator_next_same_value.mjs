// Node twin of generator_next_same_value.velt.
class Box {
  constructor(tag) {
    this.tag = tag;
  }
  tag;
  n = 1;
}
function* boxes() {
  for (let i = 0; i < 2; i++) {
    const b2 = yield i;
    b2.n += 5;
  }
}
const box = new Box("a");
const b = boxes();
b.next();
b.next(box);
b.next(box);
console.log(box.n);
const kept = [];
function* keep() {
  while (true) {
    kept.push(yield kept.length);
  }
}
const list = [1, 2];
const map = /* @__PURE__ */ new Map([["a", 1]]);
const plain = { a: { b: 1 } };
const held = { ...plain, more: true };
const k = keep();
k.next();
for (const v of [list, map, plain, held, box, "text", 7, null, void 0]) {
  k.next(v);
}
console.log(kept.length, kept[0] === list, kept[1] === map, kept[2] === plain, kept[3] === held);
console.log(kept[4] === box, kept[5], kept[6], kept[7], kept[8]);
list.push(3);
plain.a.b = 2;
console.log(kept[0], kept[2], kept[3].a === plain.a);
function* calls() {
  const f2 = yield "first";
  const g2 = yield "second";
  console.log(f2() === plain, g2(), g2());
}
function counter() {
  let n = 0;
  return () => ++n;
}
const count = counter();
const c = calls();
c.next();
c.next(() => plain);
c.next(count);
console.log(count());
function* fill() {
  while (true) {
    const x = yield 0;
    if (Array.isArray(x)) {
      x.push(x.length);
    } else if (x !== null) {
      x.n = 0;
    }
  }
}
const f = fill();
f.next();
f.next(list);
list[0] = 10;
f.next(null);
f.next(box);
f.next(list);
console.log(list.join(), box.n);
function* inner() {
  console.log("inner", (yield 1) === plain);
}
function* outer() {
  yield* inner();
  console.log("outer", (yield 2) === held);
}
const o = outer();
o.next();
o.next(plain);
o.next(held);
function* gives() {
  yield box;
  yield box;
}
const g = gives();
const first = g.next();
first.value.n = 8;
console.log(first.value === box, g.next().value === box, box.n, g.next().done);
class Failed extends Error {
  at = { line: 3 };
}
function* tries() {
  try {
    yield 1;
  } catch (e) {
    console.log(e === failed, e.at === failed.at);
    failed.at.line = 4;
    console.log(e.at.line);
  }
  yield 2;
}
const failed = new Failed("no");
const t = tries();
t.next();
console.log(t.throw(failed).value);
