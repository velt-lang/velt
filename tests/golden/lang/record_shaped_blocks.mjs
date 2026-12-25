// Twin of record_shaped_blocks.velt.
const props = { depth: 3, label: "a heap string, not an inline one", on: true };
let keys = 0;
for (let i = 0; i < 100; i++) {
  const plain = {};
  plain.depth = i;
  const copy = { ...props };
  copy.extra = i;
  keys += Object.keys(plain).length + Object.keys(copy).length;
}
console.log(keys, props.label, Object.keys(props).join(","));
