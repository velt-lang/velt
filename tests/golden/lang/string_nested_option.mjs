// Node twin of string_nested_option.velt.
class Plain {
  constructor(n) {
    this.n = n;
  }
}
class Named {
  constructor(n) {
    this.n = n;
  }
  toString() {
    return "Named(" + this.n + ")";
  }
}

function lit(x) {
  return `${x}`;
}
function cls(x) {
  return "" + x;
}
function own(x) {
  return String(x);
}
function list(x) {
  return `[${x}]`;
}
function either(x) {
  return String(x);
}
function generic(x) {
  return `${x}`;
}

console.log(lit({ v: "a" }), lit(null), lit(undefined));
console.log(cls(new Plain(1)), cls(null), cls(undefined));
console.log(own(new Named("b")), own(null), own(undefined));
console.log(list([1, 2]), list([]), list(null), list(undefined));
console.log(either([3, [4, 5].length]), either("s"), either(null), either(undefined));
console.log(generic({ v: "o" }), generic(null));
console.log(generic(new Plain(2)), generic(new Named("c")));
console.log(generic([6, 7]), generic(undefined));
function elems(x) {
  return String(x);
}
console.log(elems([{ v: 1 }, null, undefined]), elems(undefined));
