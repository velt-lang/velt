// The Node twin of tests/golden/lang/proxy_generic_key_throws.velt; its .out is what Node 22 prints.
"use strict";
class TrapError extends Error {}

function get(s, k) {
  return s[k];
}
function put(s, k, v) {
  s[k] = v;
}

function main() {
  const refusing = new Proxy({ count: 1, name: "a" }, {
    set(t, k, v, r) {
      return false;
    },
  });
  try {
    put(refusing, "count", 2);
    console.log("no error");
  } catch (e) {
    console.log("put caught", e instanceof TypeError, `${e}`);
  }
  const throwing = new Proxy({ count: 1, name: "a" }, {
    get(t, k, r) {
      if (k === "name") {
        throw new TrapError("no name");
      }
      return Reflect.get(t, k, r);
    },
  });
  try {
    console.log(get(throwing, "count"));
    console.log(get(throwing, "name"));
  } catch (e) {
    console.log("get caught", e instanceof TrapError, `${e}`);
  }
  console.log(refusing.count, get(refusing, "name"));
}
main();
