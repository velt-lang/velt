// The program of const_read_reference_asked.velt without its types.
class Bag {
  items;
  constructor(items){
    this.items = items;
  }
}
function item(i) {
  return {
    a: `element number ${i} of the list, long enough for a buffer of its own`,
    b: i
  };
}
function churn() {
  let t = 0;
  for(let i = 0; i < 40; i++)t += [
    item(i),
    item(i + 1)
  ].length;
  return t;
}
function fill(b, from, n) {
  const xs = b.items;
  for(let i = 0; i < n; i++)xs.push(item(from + i));
}
function empty(b) {
  const xs = b.items;
  xs.length = 0;
}
function refill(b, i) {
  const xs = b.items;
  xs.push(item(i));
}
function drain(b) {
  const xs = b.items;
  xs.pop();
}
function after(e, run) {
  run();
  churn();
  return `${e.a} ${e.b}`;
}
const box = {
  items: [
    item(1)
  ],
  n: 1
};
const box2 = box;
const bag = new Bag([
  item(2)
]);
const bag2 = bag;
function fromObject(o) {
  const xs = o.items;
  const r = after(xs[0], ()=>empty(box2));
  return `${r} ${xs.length}`;
}
function fromClass(o) {
  const xs = o.items;
  const r = after(xs[0], ()=>drain(bag2));
  return `${r} ${xs.length}`;
}
function first(xs, run) {
  return after(xs[0], run);
}
function passedOn(o) {
  const xs = o.items;
  return `${first(xs, ()=>empty(box2))} ${xs.length}`;
}
function passedOnClass(o) {
  const xs = o.items;
  return `${first(xs, ()=>drain(bag2))} ${xs.length}`;
}
class Reader {
  read(xs, run) {
    return after(xs[0], run);
  }
}
function byMethod(o, r) {
  const xs = o.items;
  return `${r.read(xs, ()=>empty(box2))} ${xs.length}`;
}
function byClosure(o) {
  const xs = o.items;
  const read = (ys, run)=>after(ys[0], run);
  return `${read(xs, ()=>empty(box2))} ${xs.length}`;
}
function byReduce(o) {
  const xs = o.items;
  const all = xs.reduce((s, x, i)=>{
    if (i === 0) empty(box2);
    churn();
    return `${s}${x.a} ${x.b};`;
  }, "");
  return `${all} ${xs.length}`;
}
function spread(h) {
  const m = h.m;
  const copy = {
    ...m
  };
  copy.x = 5;
  const other = {
    ...h.m
  };
  other.x = 6;
  return `${m.x} ${h.m.x} ${copy.x} ${other.x}`;
}
function main() {
  console.log(box === box2, bag === bag2, box.items === box2.items);
  console.log(fromObject(box));
  console.log(fromClass(bag));
  fill(box, 3, 1);
  console.log(passedOn(box));
  refill(bag, 4);
  console.log(passedOnClass(bag));
  fill(box, 5, 1);
  console.log(byMethod(box, new Reader()));
  fill(box, 6, 1);
  console.log(byClosure(box));
  fill(box, 7, 2);
  console.log(byReduce(box));
  const h = {
    m: {
      x: 1
    },
    n: 1
  };
  const h2 = h;
  console.log(h === h2, spread(h));
}
main();
