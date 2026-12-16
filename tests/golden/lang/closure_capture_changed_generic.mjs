// Node twin of closure_capture_changed_generic.velt.
function addRun(xs, v, f) {
  xs.push(v);
  const a = f();
  xs.push(v);
  return a * 10 + f();
}

function main() {
  const xs = [];
  console.log(addRun(xs, "a", () => xs.length), addRun(xs, "b", () => xs.length + 1));
  const ns = [5];
  console.log(addRun(ns, 7, () => ns[ns.length - 1] * ns.length), addRun(ns, 1, () => ns.length));
}

main();
