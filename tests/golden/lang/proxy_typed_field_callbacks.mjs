// Node twin of tests/golden/lang/proxy_typed_field_callbacks.velt.
class SigxError extends Error {}

let failing = "";

const state = new Proxy(
  { name: "a", priority: 1 },
  {
    get(t, k, r) {
      if (k === failing) {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
  },
);

async function main() {
  const v = await Promise.resolve(1).then((n) => state.name + n);
  console.log(v);
  const xs = [state, state];
  xs.sort((a, b) => a.priority - b.priority);
  console.log(xs.length);
  let cleaned = 0;
  xs.sort((a, b) => {
    try {
      return a.priority - b.priority;
    } finally {
      cleaned++;
    }
  });
  console.log(cleaned > 0);
  failing = "name";
  const f = () => {
    try {
      return state.name;
    } catch (e) {
      return "caught " + (e instanceof SigxError);
    }
  };
  console.log(f());
  const g = () => state.name;
  try {
    console.log(g());
  } catch (e) {
    console.log("caught free", e instanceof SigxError);
  }
}

main();
