// The Node twin of promise_result_param_widen.velt.
function make(v) {
  return async () => v;
}
const mk = make({ kind: "sq" });
mk().then((s) => console.log(s.kind));

const nested = { s: { name: "n" } };
console.log(nested.s === nested.s);
