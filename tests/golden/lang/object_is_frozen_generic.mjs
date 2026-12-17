// The Node twin of tests/golden/lang/object_is_frozen_generic.velt; its .out is what Node 22
// prints.
function frozenOf(v) {
  return Object.isFrozen(v);
}

function sealedOf(v) {
  return Object.isSealed(v);
}

function extensibleOf(v) {
  return Object.isExtensible(v);
}

class Plain {
  n = 1;
}

function main() {
  const p = Object.freeze({ x: 1 });
  const q = { x: 2 };
  const r = Object.freeze({ y: 3 });
  const n = Object.freeze({
    label: "a",
    title() {
      return "t";
    },
  });
  console.log(frozenOf(p), frozenOf(q), frozenOf(r), frozenOf(n), frozenOf(new Plain()));
  console.log(frozenOf(1), frozenOf("s"), frozenOf(true));
  const u = Math.random() < 2 ? 1 : "s";
  const none = null;
  const text = "t";
  console.log(frozenOf(u), frozenOf(none), frozenOf(text), extensibleOf(none));
  const both = null;
  console.log(frozenOf(both), extensibleOf(both), frozenOf(undefined), frozenOf(null));
  console.log(sealedOf(p), sealedOf(q), extensibleOf(p), extensibleOf(q), extensibleOf(2));
  const a = p;
  try {
    a.x = 5;
    console.log("wrote", p.x);
  } catch (e) {
    console.log("threw", e instanceof TypeError, p.x);
  }
  q.x = 3;
  console.log(q.x, Object.isFrozen(q));
}

main();
