// What flow narrowing leaves of an unset union field, which is `undefined` (#4191): once the tests
// for an object ruled that out, the rest of the union is taken as if it held a value. No read, test
// or conversion of it stops the program; only a member taken out of it would, as in JavaScript.
class Box {
  v;
  constructor(v) {
    this.v = v;
  }
}

function isText(s) {
  return s ? "text " + s : "no text";
}
function isSet(x) {
  return x ? true : false;
}
function isTwo(x) {
  return x ? typeof x : "none";
}
function orNothing(x) {
  return x === undefined;
}

let calls = 0;
function called(s) {
  calls++;
  return s;
}
function boxed() {
  calls++;
  return new Box(9);
}

class R {
  u;
  n;
  e;
  c;
  f;

  constructor() {
    this.all();
    this.u = "s";
    this.n = 1;
    this.e = "e";
    this.c = 0;
    this.f = "f";
    this.all();
    this.u = new Box(1);
    this.n = new Box(2);
    this.e = new Error("m");
    this.c = [1];
    this.f = () => "called";
    this.all();
  }

  all() {
    this.text();
    this.object();
    this.three();
    this.fields();
    this.converted();
    this.primitives();
    this.compared();
  }

  // Narrowed to its text.
  text() {
    const x = this.u;
    if (x instanceof Box) {
      console.log("box", x.v);
      return;
    }
    console.log(x ? "text" : "none", x === "s", !x, isText(x));
  }

  // Narrowed to its object.
  object() {
    const x = this.u;
    if (typeof x !== "string") {
      console.log(x ? "object" : "none", x === undefined, x == null, typeof x, !x);
      console.log(x === this.u, x !== this.u, x, isSet(x), x instanceof Box);
      const any = x;
      console.log(any);
    }
  }

  // Three members, narrowed to two.
  three() {
    const x = this.n;
    if (typeof x !== "number") {
      const y = x;
      console.log(isTwo(x), typeof y, y ? 1 : 0);
    }
    if (typeof x !== "string") {
      console.log(typeof x, x === 1, x ? 1 : 0);
    }
    if (typeof x === "string") {
      console.log("string");
    } else if (typeof x === "number") {
      console.log("number");
    } else if (x instanceof Box) {
      console.log("box");
    } else {
      console.log("neither");
    }
  }

  // The field itself, tested and then read.
  fields() {
    const m = this.e instanceof Error ? this.e.message : this.e;
    const t = typeof this.f === "function" ? this.f() : this.f;
    console.log(m || "no message", t ? t : "empty");
    const c = this.c;
    let size = 0;
    if (c instanceof Map) {
      size = c.size;
    } else if (Array.isArray(c)) {
      size = c.length;
    } else {
      size = c ? 1 : 0;
    }
    console.log(size);
  }

  // Compared with a call's result: the call is made whichever side is `undefined`.
  compared() {
    const x = this.u;
    calls = 0;
    if (!(x instanceof Box)) {
      console.log(x === called("s"), called("s") === x, x !== called("t"), calls);
    }
    if (typeof x !== "string") {
      console.log(x === boxed(), boxed() !== x, x === this.same(), calls);
    }
  }

  same() {
    calls++;
    return this.u;
  }

  // Its text beside a number, which the union of the two holds.
  primitives() {
    const c = this.u;
    const x = c instanceof Box ? c.v : c;
    const read = () => x;
    const list = [x, c instanceof Box ? c.v : c];
    console.log(x ? "some" : "empty", read() ? 1 : 0, list.length, list[0] === list[1]);
    if (x) {
      console.log(typeof x, x, read(), list);
    }
  }

  // Given to a wider type.
  converted() {
    const x = this.u;
    const wide = this.u;
    const maybe = this.u;
    console.log(x ? 1 : 0, typeof x, x === undefined, typeof wide, wide ? 1 : 0);
    console.log(maybe === undefined, typeof maybe, orNothing(this.u), isSet(this.u));
    console.log(JSON.stringify([this.u]), `${this.u}`, "" + (this.u ? 1 : 0));
  }
}
new R();

// A union whose members are one type once its brand is erased, beside such a field: always a value.
function price(n) {
  return n;
}
console.log(price(3) ? "priced" : "free", typeof price(0), JSON.stringify([price(2)]), price(1));
