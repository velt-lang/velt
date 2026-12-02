// The Node twin of tests/golden/lang/ctor_unset_array_spawn.velt (Node has no `spawn`: the task's
// function is awaited): its .out is what Node 22 prints; its stderr ends with the .stderr line.
async function useIt(c) {
  console.log(c);
  console.log(c.length);
}
let got = [];
function probe(x) {
  got = x.a;
}
function dyn(x) {}
class H {
  a;
  constructor() {
    probe(this);
    this.a = [1];
  }
}
async function main() {
  console.log("start");
  dyn(new H());
  await useIt(got);
  console.log("not reached");
}
await main();
