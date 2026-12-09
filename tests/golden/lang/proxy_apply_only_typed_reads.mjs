// Node twin of tests/golden/lang/proxy_apply_only_typed_reads.velt.
class Item {
  name = "i";
  count = 2;
}

const f = (a) => a * 2;
const traced = new Proxy(f, {
  apply(t, th, args) {
    throw new Error("boom " + String(args[0]));
  },
});

const handler = {
  has(t, k) {
    throw new Error("has " + String(k));
  },
};
const box = new Proxy({ name: "box" }, handler);

function show(it) {
  return it.name + it.count;
}

function label(b) {
  return b.name;
}

try {
  traced(1);
} catch (e) {
  console.log("caught", e.message);
}
try {
  console.log("name" in box);
} catch (e) {
  console.log("caught", e.message);
}
const it = new Item();
it.count += 1;
console.log(show(it), label(box));
