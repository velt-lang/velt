import { isDeepStrictEqual as deepEqual } from "node:util";
function main() {
  const throws = new Proxy({ a: 1 }, { get(t, k, r) { throw new Error("trap threw"); } });
  console.log("before");
  console.log("throwing", deepEqual(throws, { a: 1 }));
}
main();
