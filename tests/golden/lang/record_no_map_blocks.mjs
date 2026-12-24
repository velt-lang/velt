// A record makes its map at its first write (#379): a JSX runtime's props (a shaped literal, its
// spread copy and a rest pattern's copy of it, then read) cost no map, three heap blocks each in
// a program that shares arrays of strings and of values. Twin: record_no_map_blocks.mjs.

function restOf(r) {
  const { key, ...others } = r;
  return others;
}

const keep = [];
let total = 0;
for (let i = 0; i < 100; i++) {
  const props = { id: i, cls: "row", key: "k" };
  const copy = { ...props };
  const rest = restOf(copy);
  total += props.id + Object.keys(copy).length + Object.keys(rest).length;
  keep.push(Object.keys(rest));
}
console.log(total, keep.length, keep[0].join(","));
