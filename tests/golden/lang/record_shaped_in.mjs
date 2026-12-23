// `k in r` of a key a shaped record lacks (#379): the answer is Node's (a key of the object
// prototype is `in` a literal), and the record stays shaped, as a JSX runtime's
// `'children' in props` needs. Before, the null-prototype test behind it turned the record into
// a map: each iteration below then built one (about 1,700 blocks over the loop). The keyed form
// (a key of type `string | symbol`) and `Object.keys(r).length` keep the shape too.
// Twin: record_shaped_in.mjs.

function keyOf(i) {
  return i % 2 == 0 ? "children" : Symbol("children");
}

let found = 0;
let size = 0;
for (let i = 0; i < 100; i++) {
  const props = { row: i, label: "a heap string, not an inline one" };
  if ("children" in props) {
    found += 100;
  }
  if ("toString" in props) {
    found += 1;
  }
  const k = keyOf(i);
  if (k in props) {
    found += 1000;
  }
  const copy = { ...props };
  delete copy.label;
  size += Object.keys(props).length + Object.keys(copy).length + props.row;
}
console.log(found, size);

const r = { a: 1, b: "two" };
console.log("a" in r, "c" in r, "toString" in r, "constructor" in r, "__proto__" in r);
console.log(Object.keys(r).join(","), JSON.stringify(r));
const bare = Object.create(null);
bare.a = 1;
console.log("a" in bare, "toString" in bare, Object.keys(bare).join(","));
