// The Node twin of tests/golden/lang/never_join_void.velt; its .out is what Node 22 prints.
async function stop(s) {
  console.log("stop " + s);
  process.exit(5);
}

const note = async (s) => {
  console.log(s);
};

function pick(ok) {
  return ok ? stop : note;
}

function either(ok, a, b) {
  return ok ? a : b;
}

async function main() {
  const ok = Number("1") == 2;
  const f = ok ? stop : async (s) => { console.log(s); };
  const r = await f("x");
  console.log(typeof r, r);
  const a = await pick(ok)("p");
  console.log(typeof a, a === undefined);
  const b = await either(ok, stop, note)("e");
  console.log(`${b}`);
  const c = await [stop, note][1]("arr");
  console.log(String(c));
  let d = await f("d1");
  d = await pick(ok)("d2");
  console.log(d);
  await pick(!ok)("end");
}

main();
