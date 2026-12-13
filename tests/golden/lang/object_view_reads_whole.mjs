// Node twin of object_view_reads_whole.velt.
function main() {
  const o = { f: 1, g: 1, z: "z" };
  const v = o;
  console.log(Object.keys(v).join(), "z" in v);
  const ks = [];
  for (const k in v) {
    ks.push(k);
  }
  console.log(ks.join());
  console.log(JSON.stringify(v));
  console.log(structuredClone(v));
  console.log(v);
  o.z = "changed";
  console.log(JSON.stringify(v));
}
main();
