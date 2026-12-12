// The Node twin of tests/golden/lang/nothing_slot_chain_operand.velt (the same program without
// its types).
class Foo {
  v = 1;
  s = "x";
  f = null;
  m() {
    return 2;
  }
}

class Holder {
  foo = null;
}

function viaParam(a) {
  return a?.v ?? 7;
}

async function viaAsync(a) {
  return a?.v ?? 8;
}

async function main() {
  const a = null;
  console.log(a?.v ?? 7, a?.s ?? "d", a?.m() ?? 4, a?.f?.v ?? 5);
  const x = a?.v ?? 7;
  console.log(x, (a?.v ?? 7) + 1, [a?.v ?? 1][0]);
  let y = 3;
  y = a?.v ?? y;
  y ??= a?.v ?? 9;
  console.log(y, new Holder().foo?.v ?? 6, viaParam(null), await viaAsync(null));
  const w = a?.v || 3;
  console.log(a?.v || 7, a?.v && 5, w);
  console.log(a?.v === undefined, a?.v != null, a?.v == null, !a?.v);
  console.log(typeof a?.v, typeof a?.s, a?.v === 1, a?.s === "x");
  // A slot that holds an object reads it.
  const b = new Foo();
  console.log(b?.v ?? 7, b?.f?.v ?? 6, b?.v || 7, b?.v && 5);
  console.log(b?.v === undefined, b?.v == null, typeof b?.s, b?.v === 1, viaParam(b));
}

main();
