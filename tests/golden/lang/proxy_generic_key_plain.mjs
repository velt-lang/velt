// The Node twin of tests/golden/lang/proxy_generic_key_plain.velt (the same program without
// its types).
class TrapError extends Error {}

function get(s, k) {
  return s[k];
}

function put(s, k, v) {
  s[k] = v;
}

const cfg = { port: 80, host: "h" };

class S {
  toString() {
    put(cfg, "port", 81);
    return `${get(cfg, "host")}:${get(cfg, "port")}`;
  }
}

const g = new Proxy({ port: 1 }, {
  get(t, k, r) {
    if (k === "port") {
      throw new TrapError("x");
    }
    return Reflect.get(t, k, r);
  },
});

function main() {
  console.log(`${new S()}`);
  try {
    console.log(g.port);
  } catch (e) {
    console.log("caught", e instanceof TrapError);
  }
}
main();
