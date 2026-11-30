// The Node twin of record_view_new_key.velt.
function main() {
  const o = { x: 1, y: 2 };
  const held = o;
  const r = held;
  r["x"] = 10;
  console.log(o.x);
  r["z"] = 1;
  console.log(r["z"], Object.keys(r).join(","));
}
main();
