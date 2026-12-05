// The Node twin of tests/golden/lang/never_arg_print_async.velt; its .out is what Node 22 prints.
const nf = 5;
let acc = 0;
async function plain(n) {
  return n + 1;
}
async function viaAny(n) {
  let k = 0;
  try { acc = 5; nf(); }
  catch (e) { k = 20; }
  return k + n;
}
async function main() {
  await plain(1).then((v) => console.log("r", v, acc)).catch((e) => console.log("u", (e).message, acc));
  await plain(2).catch((e) => console.log(e, acc, true));
  await plain(3).catch((e) => console.log(`${e} ${acc}`));
  await viaAny(0).then((v) => console.log("r", v, acc)).catch((e) => console.log("u", (e).message, acc));
  console.log("end", acc);
}
main();
