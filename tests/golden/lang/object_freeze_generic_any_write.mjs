// The Node twin of tests/golden/lang/object_freeze_generic_any_write.velt; its .out is what Node 22
// prints.
function make(v) {
  const cell = { value: v, ready: true };
  return Object.freeze(cell);
}

function write(o, v) {
  try {
    o.value = v;
    console.log("wrote");
  } catch (e) {
    console.log("threw", e instanceof TypeError);
  }
}

function writeKey(o, k, v) {
  try {
    o[k] = v;
    console.log("wrote", k);
  } catch (e) {
    console.log("threw", k, e instanceof TypeError);
  }
}

const c = make(3);
write(c, 4);
writeKey(c, "ready", false);
console.log(c.value, c.ready);
const s = make("x");
write(s, "y");
console.log(s.value);
