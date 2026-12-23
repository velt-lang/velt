// The receiver of a `push` of several items (#5506) as a local, an element, a parameter, a default,
// a capture, and in a generator and an async function, while an item puts another array in the field
// it came from.
class H {
  list = ["old text, long enough for the heap"];
  rows = [["r0 text, long enough for the heap"], ["r1"]];
}

const h = new H();

function a() {
  h.list = ["new"];
  h.rows = [["n0"]];
  return "a text, long enough for the heap";
}

function b() {
  return "b";
}

const reset = () => {
  h.list = ["old text, long enough for the heap"];
  h.rows = [["r0 text, long enough for the heap"], ["r1"]];
};

function viaLet() {
  let xs = h.list;
  xs.push(a(), b());
  console.log("let", xs.join(), h.list.join());
}

function viaLetEnd() {
  let xs = h.list;
  console.log("let end", xs.push(a(), b()), h.list.join());
}

function viaElem() {
  for (const row of h.rows) {
    row.push(a(), b());
    console.log("elem", row.join());
    break;
  }
}

function viaElemEnd() {
  for (let row of h.rows) {
    console.log("elem end", row.push(a(), b()));
    break;
  }
}

function viaParam(xs) {
  return xs.push(a(), b());
}

function viaPair() {
  let [first] = h.rows;
  first.push(a(), ...[b()]);
  console.log("pair", first.join());
}

function viaLoop() {
  let xs = h.list;
  for (let i = 0; i < 2; i++) {
    xs.push(a(), b());
    xs = h.list;
  }
  console.log("loop", xs.join());
}

function viaArrow() {
  let xs = h.list;
  const put = () => xs.push(a(), b());
  console.log("arrow", put(), xs.join());
}

function viaDefault(xs = h.list) {
  xs.push(a(), b());
  console.log("default", xs.join());
}

for (const f of [viaLet, viaLetEnd, viaElem, viaElemEnd, viaPair, viaLoop, viaArrow]) {
  reset();
  f();
}
reset();
console.log("param", viaParam(h.list), h.list.join());
reset();
viaDefault();

function* gen(xs) {
  xs.push(a(), b());
  yield xs.length;
  xs.push(b(), a());
  yield xs.length;
}

reset();
for (const n of gen(h.list)) {
  console.log("gen", n);
}

async function late(xs) {
  xs.push(await Promise.resolve(a()), b());
  console.log("async", xs.join());
}

reset();
late(h.list);
