// The Node twin of tests/golden/lang/object_is_frozen_iface_value.velt; its .out is what Node 22
// prints.
class Plain {
  label = "p";
  title() {
    return "plain";
  }
}

const frozen = Object.freeze({
  label: "a",
  title() {
    return "t";
  },
});
const open = {
  label: "m",
  title() {
    return "u";
  },
};
const plain = new Plain();

function report(name, n) {
  console.log(name, n.label, Object.isFrozen(n), Object.isSealed(n), Object.isExtensible(n));
}

function poke(name, n) {
  const a = n;
  try {
    a.label = name + "!";
    console.log("wrote", name);
  } catch (e) {
    console.log("threw", name, e instanceof TypeError);
  }
}

report("frozen", frozen);
report("open", open);
report("plain", plain);
poke("frozen", frozen);
poke("open", open);
poke("plain", plain);
const all = [frozen, open, plain];
console.log(all.map((n) => Object.isFrozen(n)).join(","));
console.log(frozen.label, open.label, plain.label, frozen.title());
