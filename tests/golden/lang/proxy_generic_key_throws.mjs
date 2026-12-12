// Node twin of proxy_generic_key_throws.velt.
class TrapError extends Error {}

function get(s, k) {
  return s[k];
}
function put(s, k, v) {
  s[k] = v;
}
function twice(s, k, v) {
  put(s, k, v);
  put(s, k, v);
}

class Store {
  read(s, k) {
    return s[k];
  }
}

async function later(s, k) {
  return s[k];
}

function guarded() {
  return new Proxy(
    { count: 1, name: "a" },
    {
      get(t, k, r) {
        if (k === "name") {
          throw new TrapError("no name");
        }
        return Reflect.get(t, k, r);
      },
      set(t, k, v, r) {
        if (k === "count" && v === 7) {
          throw new TrapError("no seven");
        }
        return Reflect.set(t, k, v, r);
      },
    },
  );
}

function show(label, f) {
  try {
    f();
    console.log(label, "no error");
  } catch (e) {
    console.log(label, "caught", e instanceof TrapError, `${e}`);
  }
}

async function main() {
  const g = guarded();
  show("put", () => put(g, "count", 7));
  show("put other", () => put(g, "count", 2));
  show("get", () => console.log(get(g, "count"), get(g, "name")));
  show("through a caller", () => twice(g, "count", 7));
  show("method", () => console.log(new Store().read(g, "name")));
  try {
    console.log(await later(g, "count"));
    console.log(await later(g, "name"));
  } catch (e) {
    console.log("async caught", e instanceof TrapError, `${e}`);
  }
  const plain = { count: 3, name: "p" };
  put(plain, "name", "q");
  console.log(get(plain, "name"), get(g, "count"));
}

await main();
