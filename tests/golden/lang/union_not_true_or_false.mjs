// Node twin of union_not_true_or_false.velt.
function isV(v) {
  return v.type === "b";
}
function f(e) {
  if (e == null || e === false || e === true) {
    return "none";
  }
  if (typeof e === "string" || typeof e === "number") {
    return "text";
  }
  if (isV(e)) {
    return "v";
  }
  return "other";
}
function g(e) {
  if (e != null && e !== false && e !== true) {
    if (typeof e === "string" || typeof e === "number") {
      return "text";
    } else if (isV(e)) {
      return "v";
    }
  }
  return "none";
}
function separate(e) {
  if (e === true) {
    return "yes";
  }
  if (e === false) {
    return "no";
  }
  if (e == null) {
    return "nothing";
  }
  return typeof e === "string" ? e : e.type;
}
function negated(e) {
  return e !== true && false !== e && e !== null && typeof e !== "string" ? e.type : "none";
}
function branches(e, both) {
  if (both) {
    if (e === true || e === false) {
      return "boolean";
    }
  } else {
    if (e === false) {
      return "false";
    }
  }
  return typeof e === "string" ? e.toUpperCase() : `is ${e}`;
}
function again(e, next) {
  if (e === true) {
    return "yes";
  }
  e = next();
  if (e === false) {
    return "no";
  }
  return typeof e === "string" ? e.toUpperCase() : `is ${e}`;
}
console.log(f({ type: "b" }), f({ type: "c" }), f("x"), f(true), g({ type: "b" }), g(1));
console.log(
  separate(true),
  separate(false),
  separate(null),
  separate("s"),
  separate({ type: "t" })
);
console.log(negated(true), negated(false), negated(null), negated("s"), negated({ type: "t" }));
console.log(
  branches(true, true),
  branches(true, false),
  branches(false, false),
  branches("a", true)
);
console.log(again(false, () => true), again(false, () => "n"), again("x", () => false));
