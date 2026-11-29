// Node twin of any_not_fn_iface_async.velt: the same program with its types removed.
const o = { ob: 5, f: (x) => x + 1 };

class D {
  async go() {
    return o.ob();
  }
}

async function withTE() {
  return o.ob();
}

async function main() {
  const d = new D();
  try {
    await d.go();
  } catch (e) {
    console.log("go", e.name, e.message);
  }
  try {
    await withTE();
  } catch (e) {
    console.log("withTE", e.name, e.message);
  }
  const a = d;
  try {
    await a.go();
  } catch (e) {
    console.log("through any", e.message);
  }
  console.log(o.f(1));
}

main();
