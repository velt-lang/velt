// The Node twin of record_result_other_kind.velt.
const defaults = { host: "local" };
function options() {
  return defaults;
}
const o = options();
o["port"] = 80;
console.log(o["port"], o["host"], Object.keys(o).join());
