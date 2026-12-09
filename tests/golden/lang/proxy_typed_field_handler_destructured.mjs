// Node twin of tests/golden/lang/proxy_typed_field_handler_destructured.velt.
class SigxError extends Error {}

class Item {
  name = "i";
  rank = 1;
}

function rank(it) {
  return it.rank;
}

let g = {};
[g] = [
  {
    get(t, k, r) {
      if (k === "rank") {
        throw new SigxError("read rank");
      }
      return Reflect.get(t, k, r);
    },
  },
];
const it = new Proxy(new Item(), g);
try {
  console.log(rank(it));
} catch (e) {
  console.log("caught", e instanceof SigxError, e.message);
}

let s = {};
({ s } = {
  s: {
    set(t, k, v, r) {
      throw new SigxError("write " + String(k));
    },
  },
});
const it2 = new Proxy(new Item(), s);
try {
  it2.rank = 2;
  console.log("written");
} catch (e) {
  console.log("caught", e instanceof SigxError, e.message);
}
console.log("rank", rank(it2));
console.log("end");
