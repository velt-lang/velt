// A record makes its map at its first write (#379): a shaped literal, an empty record and a
// spread copy of a shaped one have none. Every path that reads a record's entries directly sees
// Node's answer on each: formatting, string conversion, JSON, reflection through `any`,
// `structuredClone` and `for...in`
// (a null-prototype record: record_no_map_null_proto). Twin: record_no_map.mjs.

function show(label, r) {
  const walked = [];
  for (const k in r) {
    walked.push(k);
  }
  const a = r;
  console.log(label, JSON.stringify(r), Object.keys(r).join(","), walked.join(","), String(r));
  console.log(" ", r, Object.keys(a).length, JSON.stringify(a), a.b);
}

const shaped = { a: 1, b: "two" };
show("shaped", shaped);
const empty = {};
show("empty", empty);
const copy = { ...shaped };
show("copy", copy);
const emptyCopy = { ...empty };
show("copy of empty", emptyCopy);
function restOf(r) {
  const { a, ...others } = r;
  return others;
}
const rest = restOf(shaped);
show("rest", rest);

// `structuredClone` of records of numbers: a shaped one, an empty one, a copy of each.
const nums = { a: 1, b: 2 };
const noNums = {};
const numsCopy = { ...nums };
for (const src of [nums, noNums, numsCopy, { ...noNums }]) {
  const c = structuredClone(src);
  c.z = 26;
  console.log(JSON.stringify(src), JSON.stringify(c), Object.keys(c).join(","), c);
}

const written = {};
written.k = "v";
show("written", written);
delete written.k;
show("emptied", written);
