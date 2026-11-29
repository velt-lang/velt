// Node twin of any_not_fn_async_method.velt: the same program with its types removed.
const o = { ob: 5 };
const k = "ob";

class C {
  async m() {
    o[k]();
    return 1;
  }
}

async function main() {
  try {
    await new C().m();
    console.log("resolved");
  } catch (e) {
    console.log("method", e.name, e.message);
  }
}

main();
