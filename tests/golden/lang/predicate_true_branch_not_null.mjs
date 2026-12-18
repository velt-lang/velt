// Node twin of predicate_true_branch_not_null.velt.
function isTagged(v) {
  return v !== null && typeof v.kind === "string";
}

function kindOf(x) {
  if (!isTagged(x)) {
    return "null";
  }
  return x.kind;
}

function kindIf(x) {
  if (isTagged2(x)) {
    return x.kind + "!";
  }
  return "none";
}

function isTagged2(v) {
  return v !== undefined;
}

class Box {
  kind = "box";
}

function isKinded(v) {
  return v !== null;
}

function boxKind(x) {
  if (isKinded(x)) {
    return x.kind;
  }
  return "null";
}

function isKindTagged(v) {
  return typeof v === "object" && v !== null && typeof v.kind === "string";
}

function describe(x) {
  if (!isKindTagged(x)) {
    return x === null ? "null" : "N " + x.n;
  }
  return "K " + x.kind;
}

function main() {
  console.log(describe({ kind: "k" }), describe({ kind: 1, n: 2 }), describe(null));
  const a = { kind: "A", a: 1 };
  const b = { kind: "k", b: 2 };
  console.log(kindOf(a), kindOf(b), kindOf(null));
  console.log(kindIf(a), kindIf(undefined));
  console.log(boxKind(new Box()), boxKind(a), boxKind(null));
}

main();
