// `+` with a string asks an object for its `valueOf()` first, also one written without a return
// type: its own, a base class's, a subclass's behind a value typed as the base class.
class Money {
  cents;
  constructor(cents) {
    this.cents = cents;
  }
  valueOf() {
    return this.cents / 100;
  }
}
class Tip extends Money {}
class Name {
  first = "Ada";
  valueOf() {
    return this.first;
  }
  toString() {
    return `name ${this.first}`;
  }
}
class Odd {
  valueOf() {
    return { no: "primitive" };
  }
}

const m = new Money(250);
console.log("" + m, m + " kr", `${m}`, String(m), "" + new Tip(100));
const n = new Name();
console.log("" + n, `${n}`, [n].join(), "" + new Odd());

class A {
  id = 1;
}
class V extends A {
  valueOf() {
    return 42;
  }
}
class W extends V {
           valueOf() {
    return this.id;
  }
}
class T extends A {
  toString() {
    return "T";
  }
}
function show(b) {
  console.log(b + "|", "" + b, `${b}`);
}
for (const b of [new A(), new V(), new W(), new T()]) {
  show(b);
  console.log("" + b);
}
let text = "";
text += new V();
console.log(text);

// Checked while its own result is being found.
class Pair {
  left = 1;
  other = null;
  valueOf() {
    return this.other === null ? `${this.left}` : this.left + "&" + this.other.left;
  }
}
const p = new Pair();
p.other = new Pair();
console.log("" + p, p + "!");
