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
function empty(b) {
  const xs = b.items;
  xs.length = 0;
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
