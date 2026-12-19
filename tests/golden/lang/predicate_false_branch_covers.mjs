// Node twin of predicate_false_branch_covers.velt.
function isRef(v) {
  return typeof v === "function" && "__key" in v;
}

function describe(x) {
  if (isRef(x)) {
    return "ref " + x.__key;
  }
  if (typeof x === "string") {
    return "str " + x;
  }
  return "fn " + x();
}

function run(x) {
  if (isRef(x)) {
    return "ref " + String(x());
  }
  return x === null ? "none" : "fn " + x();
}

function isKinded(v) {
  return typeof v === "object" && v !== null && "kind" in v;
}

function measure(v) {
  if (isKinded(v)) {
    return v.kind.length;
  }
  return v.length;
}

function main() {
  const r = () => 1;
  r.__key = "k";
  console.log(describe(r), describe("s"), describe(() => 2));
  console.log(run(r), run(() => 3), run(null));
  console.log(measure({ kind: "crate", size: 2 }), measure([1, 2, 3]));
}

main();
