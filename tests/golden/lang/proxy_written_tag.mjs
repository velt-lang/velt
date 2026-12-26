// `Object.prototype.toString.call` of a proxy asks its `get` trap for the tag, also over a record or an
// object that the program wrote a tag to: what the trap hides isn't shown.
function text(v) {
  return Object.prototype.toString.call(v);
}

function row(target) {
  const hides = { get: (t, k) => (k === Symbol.toStringTag ? undefined : t[k]) };
  const gives = { get: (t, k) => (k === Symbol.toStringTag ? "P" : t[k]) };
  const inner = new Proxy(target, hides);
  return [
    text(target),
    text(new Proxy(target, {})),
    text(inner),
    text(new Proxy(target, gives)),
    text(new Proxy(inner, {})),
  ].join(" ");
}

const plain = { a: 1 };
const rec = plain;
rec[Symbol.toStringTag] = "T";
console.log(row(rec));

// An object that keeps the keys its type lacks.
const bag = { a: 1 };
const o = bag;
o[Symbol.toStringTag] = "T";
console.log(row(o));
