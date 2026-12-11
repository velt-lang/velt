// Node twin of tests/golden/lang/proxy_typed_field_catch_not_fn.velt.
const target = { name: "t" };
const p = new Proxy(target, {
  get(t, k) {
    return t[k];
  },
});
console.log(p["name"]);

function plain() {
  const o = { name: "o", n: 5 };
  try {
    o["n"](2);
  } catch (e) {
    console.log("caught:", (e).message);
  }
}

async function later() {
  await Promise.resolve(0);
  return 2;
}

async function afterAwait() {
  const o = { name: "o", n: 5 };
  try {
    o["n"](await later());
  } catch (e) {
    console.log("after an await:", (e).message, e instanceof TypeError);
  }
}

plain();
afterAwait().then(() => console.log("done"));
