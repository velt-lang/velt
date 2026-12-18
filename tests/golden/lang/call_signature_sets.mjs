// Node twin of call_signature_sets.velt.
function take(p) {
  return p(1) + ":" + p("xyz");
}

function size(x) {
  return typeof x === "number" ? "n" + x : x.length;
}

function makePair(prefix) {
  let calls = 0;
  return function (x) {
    calls++;
    return typeof x === "number" ? prefix + x + "#" + calls : x.length * 10;
  };
}

class Holder {
  pair;
  constructor(p) {
    this.pair = p;
  }
  both() {
    return this.pair(2) + "/" + this.pair("ab");
  }
}

function main() {
  const impl = (x) => (typeof x === "number" ? "n" + x : x.length);
  console.log(take(impl));
  const q = impl;
  console.log(q(7), q("ab"));
  const s = size;
  console.log(take(s), s(3), s("four"));
  const m = makePair("p");
  console.log(m(1), m(2), m("abc"), take(m));
  const h = new Holder(makePair("h"));
  console.log(h.both(), h.both());
  const shown = (x, digits) => (typeof x === "number" ? x.toFixed(digits ?? 0) : x ? "yes" : "no");
  console.log(shown(3.14159, 2), shown(true), shown(false));
  const pairs = [impl, size, m];
  console.log(pairs.map((p) => p("hello") + p(5).length).join(","));
}

main();
