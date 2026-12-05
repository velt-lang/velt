// Node twin of const_read_late_call_result_caught.velt.
function call(f) {
  return f() + 1;
}

function direct() {
  try {
    const a = () => k * 2;
    const r = a();
    const k = 20;
    return "ran " + r;
  } catch (e) {
    return e instanceof ReferenceError ? "caught " + e.message : "other";
  }
}

function viaArrow() {
  try {
    const a = () => k * 2;
    const r = call(() => a());
    const k = 20;
    return "ran " + r;
  } catch (e) {
    return e instanceof ReferenceError ? "caught " + e.message : "other";
  }
}

function directCaller() {
  const a = () => k * 2;
  const r = a();
  const k = 20;
  return "ran " + r;
}


function after() {
  const a = () => k * 2;
  const k = 20;
  const r = call(() => a());
  return "ran " + r;
}

console.log(direct());
console.log(viaArrow());
try {
  console.log(directCaller());
} catch (e) {
  console.log(e instanceof ReferenceError ? "caller caught " + e.message : "other");
}
console.log(after());
