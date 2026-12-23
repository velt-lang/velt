// The Node twin of tests/golden/lang/cyc.velt (the same program without its types).
let root = null;
function made() {
  const inner = {
    an: 2,
    b: {
      bn: 3,
      a: null,
      leaf: {
        ln: 4
      }
    }
  };
  return {
    an: 0,
    b: {
      bn: 1,
      a: inner,
      leaf: {
        ln: 5
      }
    }
  };
}
const get = ()=>root ??= made();
function deepest(a) {
  let at = a;
  while(at.b !== null && at.b.a !== null){
    at = at.b.a;
  }
  return at.b === null ? null : at.b.leaf;
}
function main() {
  const x = get();
  const y = get();
  console.log(x === y, x.b === y.b, x.b?.a === y.b?.a, x.b?.leaf === y.b?.leaf);
  const xb = x.b;
  const yb = y.b;
  console.log(xb === yb, xb?.a === yb?.a, xb?.a?.b === yb?.a?.b);
  console.log(deepest(x) === deepest(y), deepest(x) === x.b?.leaf);
}
main();
