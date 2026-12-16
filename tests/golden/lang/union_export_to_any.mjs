// The Node twin of tests/golden/lang/union_export_to_any.velt; its .out is what Node 22 prints.
function use(key) {
  if (key === null) {
    return { state: "pending", value: null };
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

export const V = use(null);
export const W = use("w");

function poke(o, n) {
  o.state = "s" + n;
  console.log(n, o.state, o.value);
}

function read(o) {
  return o.state + "/" + o.value;
}

poke(V, 3);
poke(V, 4);
poke(V, 5);
console.log(read(W), read(W), read(V));
