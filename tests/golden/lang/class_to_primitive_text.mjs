class Prim {
  constructor(n) { this.n = n; }
  [Symbol.toPrimitive](hint) {
    return hint === "number" ? this.n : `Prim<${hint}:${this.n}>`;
  }
  toString() {
    return "never";
  }
}
class Bare {
  [Symbol.toPrimitive]() {
    return 7;
  }
}
class Sub extends Prim {}
class Val {
  constructor(n) { this.n = n; }
  valueOf() {
    return this.n * 10;
  }
}
class Both {
  valueOf() {
    return 1;
  }
  toString() {
    return "both";
  }
}

function texts(p) {
  return `${p} ${String(p)} ` + p;
}
function nullable(p) {
  return `${p}|${String(p)}|` + p;
}
function missing(p) {
  return `${p}|${String(p)}|` + p;
}
function vals(v) {
  return "" + v;
}
function valsMaybe(v) {
  return v + "!";
}
function valsUndef(v) {
  return `${String(v)}|` + v;
}
function bothMaybe(b) {
  return `${b}|` + b;
}
function generic(x) {
  return `${x}|${String(x)}|` + x;
}

const p = new Prim(3);
console.log(`${p}`, String(p), "" + p, p + "");
console.log(texts(p), texts(null), texts(undefined));
console.log(nullable(new Prim(4)), nullable(null));
console.log(missing(new Prim(5)), missing(undefined));
console.log(`${new Bare()}`, String(new Bare()), "b" + new Bare());
const s = new Sub(6);
console.log(`${s}`, String(s), "" + s);
let acc = "acc:";
acc += p;
acc += new Bare();
console.log(acc);
console.log(generic(p), generic(new Bare()), generic(new Val(2)), generic(1));
console.log(vals(new Val(2)), vals(null), "" + new Val(1));
console.log(valsMaybe(new Val(3)), valsMaybe(null), valsMaybe(undefined));
console.log(valsUndef(new Val(4)), valsUndef(undefined));
console.log(bothMaybe(new Both()), bothMaybe(null));
console.log(generic(p), generic(undefined), generic(new Val(5)));
