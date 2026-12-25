// A spread of a view whose object has a field the view's type lacks copies the object's own keys, as
// in Node (#4709, #6237). Node twin: object_view_spread_wider.mjs.



function main() {
  const o      = { f: 1, g: 1, z: "z" };
  console.log(Object.keys(o).join());
  const v = o                ;
  const s = { ...v };
  console.log(String(s.f), Object.keys(s).join());
}

main();
