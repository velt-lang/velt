// The Node twin of tests/golden/lang/async_never_fn_returned.velt; its .out is what Node 22 prints.
async function grow(s) { return s + "?"; }
async function stop(s) { console.log("stop " + s); process.exit(5); }
function growS(s) { return s + "!"; }
function stopS(s) { console.log("stopS " + s); process.exit(6); }

function pick(c) {
  if (c) return grow;
  return stop;
}
function pickBack(c) {
  if (c) return stop;
  return grow;
}
const pickArrow = (c) => {
  if (c) return grow;
  return stop;
};
class Picker {
  pick(c) {
    if (c) return stop;
    return grow;
  }
}
async function pickLater(c) {
  if (c) return grow;
  return stop;
}
function pickSync(c) {
  if (c) return stopS;
  return growS;
}

async function main() {
  const ok = Number("1") == 1;
  const a = await pick(ok)("a");
  console.log(typeof a, a);
  const f = pickBack(!ok);
  const b = await f("b");
  console.log(typeof b, b);
  const c = await pickArrow(ok)("c");
  console.log(typeof c, c);
  const d = await new Picker().pick(!ok)("d");
  console.log(typeof d, d);
  const g = await pickLater(ok);
  const e = await g("e");
  console.log(typeof e, e);
  const s = pickSync(!ok)("s");
  console.log(typeof s, s);
  await pick(!ok)("end");
  console.log("not reached");
}

main();
