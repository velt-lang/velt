// Node twin of for_of_readonly_array_values.velt.
for (const [k, a] of new Map([["k", ["a"]]])) console.log("entries", k, a.length);
for (const a of new Map([["k", ["a"]]]).values()) console.log("values", a.length);
for (const a of new Set([["a"]])) console.log("set", a.length);

const it = new Map([["k", ["a", "b"]]]).values();
const n = it.next();
console.log("next", n.done, n.done ? 0 : n.value.length, it.next().done);

function inFunction() {
  const out = [];
  const m = new Map([
    [1, [10, 11]],
    [2, [20]],
  ]);
  for (const [k, v] of m.entries()) out.push(`${k}:${v.join("+")}`);
  for (const k of m.keys()) out.push(`k${k}`);
  for (const v of new Set([[1, 2, 3], []]).values()) out.push(`n${v.length}`);
  for (const [a, b] of new Set([[7]]).entries()) out.push(`same ${a === b}`);
  return out.join(" ");
}
console.log(inFunction());

function tuples() {
  const out = [];
  for (const [k, [x, y]] of new Map([["p", [1, 2]]])) out.push(`${k}=${x + y}`);
  for (const t of new Set([["t", true]])) out.push(`${t[0]}${t[1]}`);
  return out.join(" ");
}
console.log(tuples());

function rows() {
  let total = 0;
  for (const r of new Map([["a", { name: "a", cells: [1, 2] }]]).values()) total += r.cells.length;
  for (const r of new Set([{ name: "b", cells: [3] }])) total += r.cells[0];
  return total;
}
console.log(rows());

function firstLengths(m) {
  const out = [];
  for (const v of m.values()) out.push(v.length);
  return out;
}
console.log(firstLengths(new Map([["x", [true]], ["y", []]])).join(","));

const spread = [...new Map([["s", ["1", "2"]]])];
console.log(spread.length, spread[0][1].length);
console.log("end");
