// Node twin of record_unknown_destructured.velt.
function name(entry) {
  const { id, name: name2 } = entry;
  if (typeof id !== "number" || !Number.isSafeInteger(id) || id <= 0) {
    return "no id";
  }
  if (typeof name2 !== "string" || name2 === "") {
    return "no name";
  }
  return name2 + (id + 1);
}
console.log(name({ id: 1, name: "a" }), name({ id: "x" }), name({ id: 2, name: 3 }), name({}));
function renamed(entry) {
  let { id: k, list } = entry;
  if (typeof k === "number" && Array.isArray(list)) {
    k = k + 1;
    return k + list.length;
  }
  return -1;
}
console.log(renamed({ id: 1, list: [1, 2] }), renamed({ id: 1 }));
const counts = { a: 1 };
const { a, b } = counts;
const { a: again } = { ...counts, a: 5 };
counts.a = 9;
console.log(a + 1, b === void 0, again);
function upper(pattern) {
  if (!Array.isArray(pattern)) {
    return pattern;
  }
  let mapped;
  for (let i = 0; i < pattern.length; i++) {
    const el = pattern[i];
    if (typeof el === "string") {
      (mapped ??= pattern.slice())[i] = el.toUpperCase();
    }
  }
  return mapped ?? pattern;
}
const p = [1, "a", null, "b"];
console.log(upper(p), p, upper([1, 2]), upper("z"));
function first(p2) {
  let m;
  (m ??= p2.slice())[0] = 9;
  return m;
}
console.log(first([1, 2]));
const lists = { a: [1, 2] };
const key = "a";
lists[key][0] = 5;
lists["a"][1] += 2;
lists.a[2] = 7;
lists[key][0]++;
console.log(lists);
const tables = { t: [{ n: 1 }] };
tables[Object.keys(tables)[0]][0].n = 4;
tables.t[1] = { n: 2 };
console.log(tables);
