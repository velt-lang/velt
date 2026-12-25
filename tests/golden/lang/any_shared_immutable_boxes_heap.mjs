// Node twin of any_shared_immutable_boxes_heap.velt.
const NOOP = () => {};
const T = Symbol.for("t.heap");

function counter() {
  let n = 0;
  return () => {
    n++;
    return n;
  };
}

function main() {
  const c = counter();
  const f = NOOP;
  const g = c;
  const s = T;
  const flags = [true, undefined];
  const u = flags[0];
  const v = flags[1];
  const w = undefined;
  const slots = [0, 0, 0, 0, 0, 0];
  for (let i = 0; i < 2000; i++) {
    slots[0] = f;
    slots[1] = g;
    slots[2] = s;
    slots[3] = u;
    slots[4] = v;
    slots[5] = w;
  }
  console.log(slots[0] === NOOP, slots[1] === c, slots[2] === T, slots[3], slots[4], slots[5]);
  console.log(slots[1](), g(), c());
}
main();
