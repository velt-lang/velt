// `k in o` with a key known only at run time on an object type: a value of the type has its
// fields, and one of an extending type tested as itself has its own, as in Node. A `Point3`
// passed as a `Point` would be a copy lacking `z` (errors/in_run_time_key_copy): it is built
// explicitly here, a new object in TypeScript too.



function has(p, key) {
  return key in p;
}

function has3(p, key) {
  return key in p;
}

const keys = ["x", "y", "z", "toString", "w"];
const plain = { x: 1, y: 2 };
const deep = { x: 1, y: 2, z: 3 };
console.log(keys.map((k) => `${k}=${has(plain, k)}`).join(" "));
console.log(keys.map((k) => `${k}=${has3(deep, k)}`).join(" "));
console.log(keys.map((k) => `${k}=${has({ x: deep.x, y: deep.y }, k)}`).join(" "));
