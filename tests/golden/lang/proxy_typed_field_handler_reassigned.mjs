// Node twin of tests/golden/lang/proxy_typed_field_handler_reassigned.velt.
class SigxError extends Error {}

class Item {
  name = "i";
  rank = 1;
}

function read(it) {
  return it.name;
}

function rank(it) {
  return it.rank;
}

let h = {
  apply(t, th, args) {
    return 1;
  },
};
h = {
  get(t, k, r) {
    if (k === "name") {
      throw new SigxError("read name");
    }
    return Reflect.get(t, k, r);
  },
};
const it = new Proxy(new Item(), h);
try {
  console.log(read(it));
} catch (e) {
  console.log("caught", e instanceof SigxError, e.message);
}
console.log("rank", rank(it));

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
const it2 = new Proxy(new Item(), g);
try {
  console.log(rank(it2));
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
const it3 = new Proxy(new Item(), s);
try {
  it3.name = "j";
  console.log("written");
} catch (e) {
  console.log("caught", e instanceof SigxError, e.message);
}
console.log(read(it3));
console.log("end");
