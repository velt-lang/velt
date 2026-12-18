// The Node twin of tests/golden/lang/object_freeze_moved_value_catch.velt; its .out is what Node
// 22 prints.
function make(v) {
  const cell = { value: v, ready: true };
  return Object.freeze(cell);
}

function setArray(c, v) {
  try {
    c.value = v;
    console.log("wrote array");
  } catch (e) {
    console.log("threw array", e instanceof TypeError);
  }
}

function setOption(c, v) {
  try {
    c.value = v;
    console.log("wrote option");
  } catch (e) {
    console.log("threw option", e instanceof TypeError);
  }
}

function setInner(c, v) {
  try {
    c.value = v;
    console.log("wrote inner");
  } catch (e) {
    console.log("threw inner", e instanceof TypeError);
  }
}

function setBox(b, v) {
  try {
    b.value = v;
    console.log("wrote box");
  } catch (e) {
    console.log("threw box", e instanceof TypeError);
  }
}

function setHolder(h, v) {
  try {
    h.value = v;
    console.log("wrote holder");
  } catch (e) {
    console.log("threw holder", e instanceof TypeError);
  }
}

const a = make([1]);
setArray(a, [2, 3]);
const o = make("a");
setOption(o, "b");
const n = make({ x: 1 });
setInner(n, { x: 2 });
const box = { value: [1] };
Object.freeze(box);
setBox(box, [2, 3]);
const holder = { value: { x: 1 } };
Object.freeze(holder);
setHolder(holder, { x: 2 });
const free = { value: [0] };
setBox(free, [4, 5]);
console.log(a.value.join(","), o.value, n.value.x, box.value.join(","), holder.value.x);
console.log(free.value.join(","));
