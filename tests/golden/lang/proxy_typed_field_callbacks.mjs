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
  failing = "name";
  const f = () => {
    try {
      return state.name;
    } catch (e) {
      return "caught " + (e instanceof SigxError);
    }
  };
  console.log(f());
}

main();
