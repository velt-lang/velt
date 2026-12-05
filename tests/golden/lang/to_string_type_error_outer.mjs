// Node twin of to_string_type_error_outer.velt.

function show(what, e) {
  console.log(what, e instanceof TypeError, e.message);
}

function makeBad() {
  return {
    toString() {
      return {};
    },
    valueOf() {
      return {};
    },
  };
}

class Named {
  constructor(name) {
    this.name = name;
  }
  toString() {
    console.log("toString of", this.name);
    return this.name;
  }
}

function outerOperands() {
  const a = Symbol("s");
  const bad = makeBad();
  try {
    console.log("a".concat(a));
  } catch (e) {
    show("concat", e);
  }
  try {
    console.log("y" + bad);
  } catch (e) {
    show("object operand", e);
  }
  try {
    console.log([a].join("-"));
  } catch (e) {
    show("join of a literal", e);
  }
  try {
    console.log(String([1, a]));
  } catch (e) {
    show("String of a list", e);
  }
  try {
    console.log("" + [a]);
  } catch (e) {
    show("plus a list", e);
  }
  try {
    console.log(`${[a]}`);
  } catch (e) {
    show("template list", e);
  }
  try {
    console.log([[a]].join());
  } catch (e) {
    show("nested join", e);
  }
  const o = { s: a };
  try {
    console.log(`${o.s}`);
  } catch (e) {
    show("member template", e);
  }
  try {
    console.log(o.s + "!");
  } catch (e) {
    show("member plus", e);
  }
}

function symbolNumbers() {
  const a = Symbol("n");
  try {
    console.log(Number(a));
  } catch (e) {
    show("Number of a symbol", e);
  }
  try {
    console.log(+a);
  } catch (e) {
    show("unary plus of a symbol", e);
  }
}

function typedJoins() {
  try {
    const xs = [Symbol("m")];
    console.log(xs.join());
  } catch (e) {
    show("symbol[] join", e);
  }
  try {
    const xs = ["a", Symbol("m")];
    console.log(xs.join("-"));
  } catch (e) {
    show("union join", e);
  }
  try {
    const xs = [null, Symbol("m")];
    console.log(xs.join("|"));
  } catch (e) {
    show("nullable join", e);
  }
  try {
    const xs = [["a"], ["b", Symbol("m")]];
    console.log(xs.join(";"));
  } catch (e) {
    show("nested typed join", e);
  }
  try {
    const xs = [new Named("p"), Symbol("m"), new Named("never")];
    console.log(xs.join());
  } catch (e) {
    show("class then symbol", e);
  }
  try {
    const xs = ["x", null, "y"];
    const ys = [["a", "b"], [], ["c"]];
    const none = [];
    console.log(xs.join("|"), ys.join(";"), `[${none.join("-")}]`);
  } catch (e) {
    show("no symbol", e);
  }
  const outside = ["o", "k"];
  console.log(outside.join("/"));
}

outerOperands();
symbolNumbers();
typedJoins();

const top = Symbol("top");
try {
  console.log(`${top}`);
} catch (e) {
  show("module top level", e);
}
console.log("done");
