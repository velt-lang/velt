// The Node twin of tests/golden/lang/module_static_block_order.velt (the same program without its
// types).
import { av, bw, seen } from "./_module_static_block_order/m.mjs";
function main() {
  console.log("main", av, bw, seen);
}
main();
