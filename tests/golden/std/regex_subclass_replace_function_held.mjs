// What Node does with tests/golden/std/regex_subclass_replace_function_held.velt, which Velt
// refuses (its .err): each held regex may be an `R`, whose `[Symbol.replace]` gets the function.
class R extends RegExp {
  [Symbol.replace](s, r) {
    return "own:" + typeof r;
  }
}

class Plain extends RegExp {}

class Holder {
  re = new R("b");
}

function viaParam(re) {
  return "abc".replace(re, (m) => m.toUpperCase());
}

const held = new R("b");
console.log("abc".replace(held, (m) => m.toUpperCase()));
const holder = new Holder();
console.log("abc".replace(holder.re, (m) => m + m));
console.log(viaParam(new R("b")));
const plain = new Plain("b");
console.log("abc".replace(plain, (m) => m.toUpperCase()));
console.log("abc".replace(held, "-"));
console.log("abc".replace(new Plain("b"), (m) => m.toUpperCase()));

class Assigned {
  re = /b/;
  constructor() {
    this.re = new R("b");
  }
}

let mutable = new R("b");
console.log("abc".replace(mutable, (m) => m.toUpperCase()));
const assigned = new Assigned();
console.log("abc".replace(assigned.re, (m) => m + m));

class Plainly {
  re = /b/;
}

class Redeclared extends Plainly {
  re = new R("b");
}

function viaHolder(h) {
  return "abc".replace(h.re, (m) => m.toUpperCase());
}

console.log(viaHolder(new Redeclared()));
