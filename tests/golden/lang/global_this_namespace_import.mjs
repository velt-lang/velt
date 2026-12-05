// The Node twin of tests/golden/lang/global_this_namespace_import.velt (the same program without
// its types).
import * as Math from "./_global_this_namespace_import/m.mjs";
function main() {
  console.log(globalThis.Math.max(1, 2), Math.v, Math.max(1, 2));
  const f = () => globalThis.Math.min(3, 4);
  console.log(f());
}
main();
