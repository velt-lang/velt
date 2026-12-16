// The Node twin of tests/golden/lang/object_freeze_union_member_export.velt; its .out is what
// Node 22 prints.
const INERT = Object.freeze({
  state: "pending",
  value: null,
});

function use(key) {
  if (key === null) {
    return INERT;
  }
  return {
    get state() {
      return "ready";
    },
    get value() {
      return key;
    },
  };
}

const props = {};
const src = { a: 1 };
for (const k in src) {
  props[k] = src[k];
}

export const U = (() => {
  const u = use(null);
  return u;
})();
export const V = use(null);

function poke(o, n) {
  try {
    o.value = n;
    console.log("wrote", n);
  } catch (e) {
    console.log("threw", n, e instanceof TypeError);
  }
}

poke(U, 1);
poke(U, 2);
poke(V, 3);
poke(V, 4);
console.log(U.value, V.value, props.a);
