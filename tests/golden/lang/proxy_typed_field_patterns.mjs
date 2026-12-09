// Node twin of tests/golden/lang/proxy_typed_field_patterns.velt.
class SigxError extends Error {}

let failing = "";

function make(v) {
  return new Proxy(v, {
    get(t, k, r) {
      if (k === failing) {
        throw new SigxError("read " + String(k));
      }
      return Reflect.get(t, k, r);
    },
  });
}

const state = make({
  name: "a",
  count: 0,
  inner: make({ label: "l" }),
  tags: ["x"],
});
const items = [make({ name: "i1", n: 1 }), make({ name: "i2", n: 2 })];

function taken() {
  const { name } = state;
  return name;
}

function both() {
  const { name, count } = state;
  return name + count;
}

function param({ name }) {
  return name;
}

const arrow = ({ name }) => name;

function loop() {
  let out = "";
  for (const { name, n } of items) {
    out += name + n;
  }
  return out;
}

function nested() {
  const {
    inner: { label },
  } = state;
  return label;
}

function withDefault() {
  const { name = "d" } = state;
  return name;
}

function assigned() {
  let name = "";
  let tags = [];
  ({ name, tags } = state);
  return name + tags.length;
}

function mapped() {
  return items.map(({ name }) => name).join("");
}

let caught = 0;
let other = 0;
for (let round = 0; round < 3; round++) {
  for (const k of ["name", "count", "n", "label", "inner", "tags"]) {
    failing = k;
    for (let i = 0; i < 9; i++) {
      try {
        if (i === 0) taken();
        else if (i === 1) both();
        else if (i === 2) param(state);
        else if (i === 3) arrow(state);
        else if (i === 4) loop();
        else if (i === 5) nested();
        else if (i === 6) withDefault();
        else if (i === 7) assigned();
        else mapped();
      } catch (e) {
        if (e instanceof SigxError) {
          caught++;
        } else {
          other++;
        }
      }
    }
  }
}
failing = "";
console.log(caught, other);
console.log(taken(), both(), param(state), arrow(state), loop());
console.log(nested(), withDefault(), assigned(), mapped());
