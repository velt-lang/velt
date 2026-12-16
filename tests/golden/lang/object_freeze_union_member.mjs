// The Node twin of tests/golden/lang/object_freeze_union_member.velt; its .out is what Node 22
// prints.
const INERT = Object.freeze({
  state: "pending",
  value: null,
  loading: true,
  match: (arms) => arms.pending?.(),
});

function use(key) {
  if (key === null) {
    return INERT;
  }
  const st = { s: "ready", d: key };
  return {
    get state() {
      return st.s;
    },
    get value() {
      return st.d;
    },
    get loading() {
      return false;
    },
    match(arms) {
      return arms.pending?.();
    },
  };
}

// The same in an option: the frozen object, another object or `null`.
const FIXED = Object.freeze({ a: 1, s: "x" });
function maybe(n) {
  if (n === 0) {
    return FIXED;
  }
  if (n === 1) {
    return null;
  }
  return { a: 2, s: "y" };
}

function write(o, k, v) {
  try {
    o[k] = v;
    console.log("wrote", k);
  } catch (e) {
    console.log("threw", k, e instanceof TypeError);
  }
}

const props = {};
const src = { a: 1, b: 2 };
for (const k in src) {
  props[k] = src[k] * 10;
}
console.log(props.a, props.b);

const frozen = use(null);
const live = use("x");
console.log(frozen.state, frozen.value, frozen.loading, frozen.match({ pending: () => "p" }));
console.log(live.state, live.value, live.loading, live.match({ pending: () => "q" }));
write(frozen, "state", "ready");
write(frozen, "loading", false);
try {
  frozen.state = "errored";
  console.log("wrote state");
} catch (e) {
  console.log("threw state", e instanceof TypeError);
}
console.log(frozen.state, frozen.loading, live.state);
console.log(use(null) === INERT);
const fixed = maybe(0);
const open = maybe(2);
write(fixed, "a", 5);
write(open, "a", 5);
console.log(maybe(1), fixed.a, open.a, FIXED.a);
