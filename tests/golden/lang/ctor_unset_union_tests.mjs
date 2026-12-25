// A union field that code reads before the constructor assigns it is `undefined` (#4191), and a
// test of it answers for `undefined`, as in JavaScript: the read itself stops nothing, also where
// the value went through a variable, a call, an object or another field first.
class Box {
  v;
  constructor(v) {
    this.v = v;
  }
}

class R {
  u;
  copy;

  constructor() {
    this.look("before");
    this.u = "s";
    this.look("string");
    this.u = new Box(3);
    this.look("box");
    this.u = "";
    this.look("empty");
    this.copy = this.u;
  }

  get() {
    return this.u;
  }

  look(at) {
    const u = this.u;
    console.log(at, this.u ? "set" : "unset", !this.u, u ? 1 : 0, this.get() ? 1 : 0);
    console.log(this.u instanceof Box, u instanceof Box, this.u === "s", this.u === u);
    console.log(typeof this.u, typeof u, typeof this.u === "object", typeof u !== "string");
    console.log(this.u === undefined, u !== undefined, u == null, typeof u === "undefined");
    const d = this.u ?? "none";
    const e = this.u || "or";
    console.log(typeof d, d === "none", typeof e, e === "or");
    if (this.u && at !== "") {
      console.log("and");
    }
    switch (typeof this.u) {
      case "string":
        console.log("a string of", this.u.length);
        break;
      case "object":
        console.log("an object");
        break;
      default:
        console.log("neither");
    }
    this.copy = this.u;
    const any = this.u;
    const list = [this.u, u];
    const maybe = u;
    console.log(any === undefined, any, this.copy === this.u, typeof this.copy, maybe === null);
    console.log(this.u, `${typeof list[1]}`, list, { held: this.u }, this);
  }
}
new R();

// The base's constructor runs before the subclass's field is assigned.
class Base {
  constructor() {
    this.hook();
  }
  hook() {}
}
class Sub extends Base {
  g = "g";
  hook() {
    console.log(this.g ? "set" : "unset", typeof this.g, this.g instanceof Map);
  }
}
const sub = new Sub();
sub.hook();
sub.g = () => 2;
sub.hook();
sub.g = new Map();
sub.hook();

// A field of a type parameter that is such a union.
class Slot {
  held;
  constructor(x) {
    this.look();
    this.held = x;
    this.look();
  }
  look() {
    console.log(this.held ? "set" : "unset", typeof this.held, this.held === undefined);
  }
}
new Slot("a");
new Slot(new Box(1));
