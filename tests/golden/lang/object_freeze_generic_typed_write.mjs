// The Node twin of tests/golden/lang/object_freeze_generic_typed_write.velt; its .out is what Node
// 22 prints.
function make(v) {
  const cell = { value: v, ready: true };
  return Object.freeze(cell);
}

function set(c, v) {
  try {
    c.value = v;
  } catch (e) {
    console.log("threw in set", e instanceof TypeError);
  }
}

const c = make(3);
try {
  c.value = 4;
  console.log("wrote value");
} catch (e) {
  console.log("threw value", e instanceof TypeError);
}
try {
  c.ready = false;
  console.log("wrote ready");
} catch (e) {
  console.log("threw ready", e instanceof TypeError);
}
try {
  c.value += 1;
  console.log("wrote value +=");
} catch (e) {
  console.log("threw value +=", e instanceof TypeError);
}
const d = c;
try {
  d.value = 5;
  console.log("wrote alias");
} catch (e) {
  console.log("threw alias", e instanceof TypeError);
}
set(c, 6);
console.log(c.value, c.ready, d.value);
