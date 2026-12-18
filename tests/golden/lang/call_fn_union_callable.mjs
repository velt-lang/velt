// Node twin of call_fn_union_callable.velt.
function call(f, n) {
  return String(f(n));
}

function callTwice(fs) {
  let i = 0;
  return fs.map((f) => f(i++) + f(i++));
}

function main() {
  const r = (n) => n * 10;
  r.__key = "tens";
  const plain = (n) => n + 1;
  console.log(call(r, 2), call(plain, 2), r.__key);
  console.log(callTwice([r, plain, r]).join(","));
}

main();
