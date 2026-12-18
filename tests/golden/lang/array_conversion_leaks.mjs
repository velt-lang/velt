// Node twin of array_conversion_leaks.velt: the same program with its types removed.

function g(v) {
  if (v === undefined) return "u";
  const a = v;
  return String(a[0]);
}

function three(v) {
  if (!v) return "none";
  const a = v;
  return String(a[a.length - 1]);
}

function bools() {
  const r = [true, false, false];
  const p = r;
  console.log(r.length, p.length, p[0]);
}

for (let i = 0; i < 3; i++) console.log(g(["q" + i]), g([i]), g(undefined));
console.log(three([1, 2]), three(["x", "y"]), three([true]), three(undefined));
bools();
const r = [true, false];
const p = r;
console.log(p.length);
