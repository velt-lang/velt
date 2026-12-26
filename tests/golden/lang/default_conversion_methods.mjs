class Texts {
  toString() { return `<${this.name()}>`; }
  toJSON() { return `json ${this.name()}`; }
}
class A extends Texts { name() { return "a"; } }
class B extends A { name() { return "b"; } }
class Own extends A { toString() { return "own"; } }
class G extends Texts { constructor(v) { super(); this.v = v; } name() { return `g ${this.v}`; } }
const a = new A();
console.log(a.toString(), `${a}`, String(a), "" + a, JSON.stringify(a), JSON.stringify({ a: [a] }));
console.log(`${new B()}`, `${new Own()}`, `${new G(3)}`, [a, new B()].join());
for (const h of [a, new B(), new Own(), new G("x")]) console.log(`${h}`, h + "!", JSON.stringify(h));
class Quiet extends Texts { name() { return "quiet"; } toString() { return "word"; } }
class Rich extends Texts { name() { return "rich"; } toString() { return "plain"; } }
class Loud { toString() { return "loud"; } }
const words = ["word", new Loud(), new Quiet()];
console.log(words.join(), `${words[2]}`, words[2].toString());
const rich = new Rich();
console.log(`${rich}`, rich.toString(), JSON.stringify(rich));
class C { n = 4; valueOf() { return this.n; } }
const c = new C();
console.log(+c, c * 2, c > 3, c == 4, c + 1);
class P { [Symbol.toPrimitive](hint) { return hint === "number" ? 7 : hint; } }
const p = new P();
console.log(+p, `${p}`, p + "", p - 1);
