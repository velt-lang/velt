// The Node twin of tests/golden/lang/generic_record_key.velt (the same program without its
// types).
function key(x, k) {
  return x[k];
}

function put(x, k, v) {
  x[k] = v;
}

function num(x, k) {
  return x[k];
}

function text(x, k) {
  return x[k];
}

function lists(x, k, v) {
  x[k] = v;
}

function main() {
  const r = { a: 1 };
  console.log(key(r, "a"));
  console.log(key(r, "missing"));
  put(r, "b", "two");
  console.log(key(r, "b"), Object.keys(r).join(","));
  const n = { x: 4 };
  console.log(num(n, "x") + 1);
  const o = { a: 7, b: 8 };
  console.log(key(o, "b"));
  const s = { a: "hello" };
  for (let i = 0; i < 3; i++) {
    console.log(text(s, "a") + i);
  }
  const l = {};
  lists(l, "x", ["p", "q"]);
  lists(l, "x", ["r"]);
  console.log(l["x"].join(","));
}
main();
