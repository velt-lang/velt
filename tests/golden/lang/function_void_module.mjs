// The Node twin of tests/golden/lang/function_void_module.velt (the same program without its types).
const xs           = [];
let n = 0;

function mk() {
  if (n > 99) {
    throw new Error("mk");
  }
  return (s        ) => xs.push(s);
}

let v = (s        ) => xs.push(s);

class K {
  f                      = v;
  g                      = mk();
  h                               = mk();
  arr                          = [v, mk()];
}

const o                               = { run: v };
const rec                                      = { a: v, b: mk() };
const tbl                                  = [
  ["a", v],
  ["b", mk()],
];
const one                      = v;
const opt                                    = mk();

function main() {
  const os = [{ run: mk() }, { run: (s        ) => {} }];
  os[0].run("os");
  const arr = [mk()];
  const t = [arr[0], (s        ) => {}];
  t[0]("t");
  const u = xs.length > 0 ? { r: mk() } : { r: (s        ) => {} };
  u.r("u");
  const k = new K();
  k.f("f");
  k.g("g");
  k.h ("h");
  k.arr[0]("x");
  k.arr[1]("y");
  o.run("o");
  rec["a"]("ra");
  rec["b"]("rb");
  for (const [n, f] of tbl) {
    f(n);
  }
  one("one");
  opt ("opt");
  console.log(xs.join());
}

main();
