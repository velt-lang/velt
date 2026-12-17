// Node twin of arrow_null_result_unknown.velt.
function u(f) {
  const r = f();
  return r ? [r.v] : [];
}

const out = u(() => null);
out.push(1);
out.push("two");
console.log(out.length);
console.log(u(() => ({ v: 5 })));

function first(f) {
  const r = f();
  return r ? 1 : 0;
}
console.log(first(() => null));
