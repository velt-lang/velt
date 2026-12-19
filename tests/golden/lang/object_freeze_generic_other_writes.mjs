// The Node twin of tests/golden/lang/object_freeze_generic_other_writes.velt; its .out is what
// Node 22 prints.
function make(v) {
  const cell = { value: v, ready: true };
  return Object.freeze(cell);
}

function makeReadonly(v) {
  const cell = { value: v };
  return Object.freeze(cell);
}

const c = make(3);
const r = makeReadonly(7);

const o = { value: 1 };
o.value = 2;

const mine = { value: 1, ready: false };
mine.value = 9;
mine.ready = true;

const plain = { value: 10 };
plain.value = 11;

console.log(c.value, c.ready, r.value);
console.log(o.value, mine.value, mine.ready, plain.value);
