function differs(e) {
  const s = e;
  return s != "x";
}
function missing(e) {
  const s = e;
  return s == null;
}
function named(e) {
  const s = e;
  if (s.name != "Error") {
    return "other";
  }
  return s.message;
}
class Loud {
  valueOf() {
    throw new Error("valueOf");
  }
}
console.log(differs("x"), differs("y"), differs({}), named(new Error("m")), named({ name: 1 }));
console.log(missing(null), missing(undefined), missing(new Loud()));
try {
  console.log(differs(new Loud()));
} catch (e) {
  console.log("caught", String(e));
}
