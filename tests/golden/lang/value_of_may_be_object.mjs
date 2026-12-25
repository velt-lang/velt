// The Node twin of tests/golden/lang/value_of_may_be_object.velt: its .out is what Node 22 prints.
// `+` with a string asks an object's `valueOf()` first, and takes what it gives when that is a
// primitive (#1465). Where its type doesn't say so (`any`, `unknown`, a union, a type parameter),
// that is known once it has run: an object goes on to `toString()`. A list asks `toString()` first.
class Loose {
  n = 0;
  valueOf() {
    this.n++;
    return this.n;
  }
  toString() {
    return "loose";
  }
}

class Only {
  valueOf() {
    return 43;
  }
}

class Gives {
  what;
  constructor(what) {
    this.what = what;
  }
  valueOf() {
    return this.what;
  }
  toString() {
    return "text";
  }
}

class InField {
  valueOf = () => 12;
  toString() {
    return "field";
  }
}

class Either {
  valueOf() {
    return 5;
  }
  toString() {
    return "s";
  }
}

class Held {
  value;
  constructor(value) {
    this.value = value;
  }
  valueOf() {
    return this.value;
  }
  toString() {
    return "held";
  }
}

class Base {
  toString() {
    return "base";
  }
}

class Derived extends Base {
  valueOf() {
    return "derived";
  }
}

class Texts {
  toString() {
    return [1, 2];
  }
  valueOf() {
    return "value";
  }
}

class Throws {
  valueOf() {
    throw new Error("from valueOf");
  }
  toString() {
    return "ok";
  }
}

class Neither {
  toString() {
    return {};
  }
  valueOf() {
    return {};
  }
}

const loose = new Loose();
let s = "s";
s += loose;
console.log("" + loose + loose, loose.n, s, `${loose}`, String(loose));
console.log("" + new Only(), new Only() + "!");
for (const what of [1, "a", true, null, undefined, { a: 1 }, [2]]) {
  console.log("" + new Gives(what));
}
console.log("" + new Either(), "" + new Held(3), "" + new Held("x"), "" + new Held(4));
for (const b of [new Base(), new Derived()]) {
  console.log("" + b, `${b}`);
}
const inField = new InField();
console.log("" + new InField(), "" + inField, `${new InField()}`);
const none = s.length > 99 ? new Only() : null;
const some = s.length > 99 ? undefined : new Only();
console.log("" + none, "" + some);
console.log([new Texts(), new Texts()].join(";"), String([new Texts()]), "" + [new Texts()]);
const nested = [new Base(), [1, 2]];
const mixed = [1, nested];
console.log(mixed.join("-"), `${mixed}`);

function attempt(run) {
  try {
    console.log(run());
  } catch (e) {
    console.log("caught", e.message);
  }
}
attempt(() => "" + new Throws());
attempt(() => `${new Throws()}`);
try {
  console.log("" + new Neither());
} catch (e) {
  console.log("caught", e.message);
}

// An object literal's `valueOf()`, and one that gives nothing.
class Quiet {
  valueOf() {}
  toString() {
    return "quiet";
  }
}
const five = { valueOf: () => 5 };
const nullish = {
  valueOf() {
    return null;
  },
};
const literal = {
  valueOf() {
    return {};
  },
  toString() {
    return "text";
  },
};
const named = {
  name: "n",
  valueOf() {
    return this.name;
  },
};
console.log("" + new Quiet(), "" + five, "" + nullish, "" + literal, "" + named, `${literal}`);

// Of a subclass, where the value is held as its base class: its own text, and a `catch` takes
// what it throws.
class Below {
  toString() {
    return "below";
  }
}
class BelowFive extends Below {
  valueOf() {
    return 5;
  }
}
class BelowObject extends BelowFive {
  valueOf() {
    return {};
  }
  toString() {
    return "object";
  }
}
class BelowFails extends Below {
  valueOf() {
    throw new Error("no value");
  }
}
function belowText(h) {
  try {
    return "" + h;
  } catch (e) {
    return "caught " + e.message;
  }
}
for (const h of [new Below(), new BelowFive(), new BelowObject(), new BelowFails()]) {
  console.log(belowText(h));
}
