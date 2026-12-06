// Node twin of tests/golden/lang/object_as_record_delete.velt: the object sealed.
function drop(r, k) {
  delete r[k];
}
function main() {
  const other = Object.seal({ a: 1, b: 2 });
  drop(other, "c");
  console.log(JSON.stringify(other));
  drop(other, "b");
  console.log("not reached");
}
main();
