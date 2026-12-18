// The Node twin of tests/golden/lang/object_freeze_generic_shape_iface.velt; its .out is what
// Node 22 prints.
function make(v) {
  return Object.freeze({ value: v });
}

function bump(n) {
  try {
    n.value = n.value + 1;
    console.log("bumped");
  } catch (e) {
    console.log("threw in bump", e instanceof TypeError);
  }
}

const c = make(3);
const n = c;
try {
  n.value = 4;
  console.log("wrote");
} catch (e) {
  console.log("threw", e instanceof TypeError);
}
bump(make(10));
const free = { value: 1 };
bump(free);
console.log(c.value, n.value, Object.isFrozen(n), free.value, Object.isFrozen(free));
