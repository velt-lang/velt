function first(c) { for (const x of c) { return x; } return null; }
function all(c) { const out = []; for (const x of c) { out.push(x); } return out; }
function count(it) { let n = 0; for (const x of it) { n++; } return n; }
function sum(c) { let t = 0; for (const x of c) { t += x; } return t; }
function collect(c) { const out = []; for (const x of c) { out.push(x); } return out; }
function main() {
  console.log(first([7, 8]));
  const m = new Map([["a", 1]]);
  console.log(first(m));
  const s = new Set([3]);
  console.log(first(s));
  console.log(all(["x", "y"]), all([{ n: 1 }, { n: 2 }]), all([[1, 2], [3]]), all([]));
  const pairs = [["p", 1], ["q", 2]];
  console.log(all(pairs));
  const a = [4, 5, 6];
  console.log([...a], Array.from(a), count(a));
  console.log(sum(a), collect(a), collect(["s", "t"]));
  console.log(all(m), all(s), count(m), [...s]);
  console.log(all("hé"), first(""));
}
main();
