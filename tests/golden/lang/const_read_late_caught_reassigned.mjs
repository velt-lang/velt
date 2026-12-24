// The Node twin of tests/golden/lang/const_read_late_caught_reassigned.velt; its .out is what Node 22 prints.
function main() {
  let h = () => 0;
  h = () => b();
  const b = () => k.v;
  try {
    console.log(h());
  } catch (e) {
    console.log(e.name);
  }
  const k = { v: 1 };
  console.log(h());
}

main();
