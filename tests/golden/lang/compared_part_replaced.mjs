// The comparison of two values, generated for their type, may run code of the program: here a
// trap that gives the field one of them was read from another value. What was read stays in use
// until the comparison is done.
import { isDeepStrictEqual } from "node:util";


class Holder {
  item = { a: ["one" + process.argv.length, "two"], b: "b" };
}

function same(x, y) {
  return isDeepStrictEqual(x.item, y.item);
}

function main() {
  const x = new Holder();
  const y = new Holder();
  let reads = 0;
  x.item = new Proxy(x.item, {
    get(target, key) {
      reads += 1;
      if (reads === 1) {
        x.item = { a: ["other" + reads], b: "new" };
      }
      return Reflect.get(target, key);
    },
  });
  console.log(same(x, y), x.item.b, x.item.a.length);
  console.log(same(x, y));
}

main();
