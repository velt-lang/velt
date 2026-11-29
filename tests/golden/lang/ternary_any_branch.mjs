// Node twin of ternary_any_branch.velt: the same program with its types removed.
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
}

main();
