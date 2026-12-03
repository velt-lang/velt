// Node twin of ternary_any_branch.velt: the same program with its types removed.
function id(x) {
  return x;
}

function main() {
  const a = [1];
  const b = a === undefined ? "u" : a.name;
  console.log(typeof b, b);
  console.log(`${a === undefined ? "u" : a.name}`);
  const n = a.length > 0 ? a[0] : 0;
  console.log(typeof n, n + 1);
  const o = { name: "o" };
  const s = o === undefined ? "u" : o.name;
  console.log(typeof s, s.length);
  const m = o.missing ? 1 : o.missing;
  console.log(m);
  // With an expected type: `+=` on a string and a number, a type parameter, `+` with a string.
  const c = { z: false, v: 2, k: false };
  let text = "p";
  text += c.z ? "q" : c.v;
  console.log(text);
  let num = 1;
  num += c.z ? 1 : c.w;
  console.log(num);
  const d = { z: false, v: "s" };
  const r = id(d.z ? 0 : d.v);
  console.log(r, typeof r);
  console.log("x" + (c.k ? c.k : 1));
  let total = 0;
  for (let i = 0; i < 3; i++) {
    total += c.z ? 1 : c.v;
  }
  console.log(total);
  const typed = c.z ? 1 : c.v;
  console.log(typed + 1);
  const cast = c.z ? 7 : c.v;
  console.log(cast * 2);
}

main();
