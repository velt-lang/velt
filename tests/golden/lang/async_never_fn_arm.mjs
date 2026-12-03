// The Node twin of tests/golden/lang/async_never_fn_arm.velt; its .out is what Node 22 prints.
async function stop(s) { console.log("stop " + s); process.exit(5); }
async function grow(s) { return s + "?"; }

function either(c, a, b) {
  return c ? a : b;
}

async function main() {
  const ok = Number("1") == 1;
  const f = !ok ? stop : async (s) => { console.log("arm " + s); };
  await f("f");
  const g = ok ? async (s) => { console.log("arm " + s); } : stop;
  await g("g");
  const h = either(!ok, stop, async (s) => { console.log("either " + s); });
  await h("h");
  const k = either(ok, async (s) => { console.log("either " + s); }, stop);
  await k("k");
  const m = either(!ok, stop, grow);
  console.log(await m("m"));
  // Typed by its context, a body that never ends keeps `Promise<never>`.
  const n = async (s) => { throw new Error("n " + s); };
  try {
    await n("thrown");
  } catch (e) {
    console.log(e.message);
  }
  const last = ok ? stop : async (s) => { console.log("arm " + s); };
  await last("end");
  console.log("not reached");
}

main();
