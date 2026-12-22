// Casts between overload sets whose signatures return promises, of a call's result evaluated once
// (#5461).
let made = 0;
function make() { made++; return (async (x, k) => { await null; return x; }); }
async function main() {
  const a = make();
  const b = a;
  const c = a;
  console.log(await b(1), await b('s'), await c(2), await c('t'), await a(3, 'k'));
  const d = make();
  const e = make();
  console.log(await d(4), await e('e'), made);
  const same = a;
  console.log(await same(1));
  let v = a;
  v = make();
  console.log(await v('v'), await a('still'));
}
main();
