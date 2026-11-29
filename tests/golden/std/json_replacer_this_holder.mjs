// The Node twin of tests/golden/std/json_replacer_this_holder.velt (the same program without its
// types).
class Pt {
  x = 1;
  y = 2;
  d = new Date(0);
}

const seen = [];
const out = JSON.stringify(
  { a: 1, b: 2, p: new Pt(), list: [1, { c: "x" }] },
  function (k, v) {
    seen.push(`${k}:${this instanceof Pt}:${Array.isArray(this)}:${typeof this[k]}`);
    if (k === "a") {
      this.b = 99;
    }
    return v;
  },
);
console.log(out);
console.log(seen.join(" "));

const same = JSON.stringify(
  { a: { b: [1, { c: "x" }, [true]] } },
  function (k, v) {
    if (typeof v !== "object") {
      console.log(k, this[k] === v);
    }
    return v;
  },
  2,
);
console.log(same);

function inHolder(k, v) {
  return k === "" ? v : k in this ? v : "missing";
}
console.log(JSON.stringify([1, [2, 3], { z: null }], inHolder));

const cyc = { name: "c", self: null };
cyc.self = cyc;
try {
  JSON.stringify(cyc, function (k, v) {
    return v;
  });
} catch (e) {
  console.log(e.name);
}
