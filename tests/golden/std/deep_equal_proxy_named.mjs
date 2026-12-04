import { isDeepStrictEqual as deepEqual } from "node:util";
class Date { t = 1; }
class RegExp { source = "a"; }
function main() {
  const d = new Date();
  const r = new RegExp();
  console.log(deepEqual(new Proxy(d, {}), d), deepEqual(new Proxy(r, {}), r));
  console.log(deepEqual(new Proxy(d, {}), new Date()), deepEqual(d, new Proxy(new Date(), {})));
}
main();
