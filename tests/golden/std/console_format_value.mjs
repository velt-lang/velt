// The Node twin of tests/golden/std/console_format_value.velt: `console.log`'s format specifiers
// in a format string known only as the program runs (#4542).
function fmt(s) {
  return s;
}

class Point {
  constructor(x, y) {
    this.x = x;
    this.y = y;
  }
  toString() {
    return `(${this.x}, ${this.y})`;
  }
}

class Plain {
  constructor() {
    this.a = 1;
    this.inner = { b: 2 };
  }
}

class Shout extends Error {
  toString() {
    return `Shout! ${this.message}`;
  }
}

function label() {
  return "%s has %d items";
}

const nested = { a: { b: { c: 1 } }, list: [1, [2, [3]]] };

// %s
console.log(fmt("%s!"), "hi");
console.log(fmt("%s|%s|%s|%s"), 1.5, -0, NaN, Infinity);
console.log(fmt("%s|%s|%s"), true, null, undefined);
console.log(fmt("%s"), Symbol("k"));
console.log(fmt("%s"), nested);
console.log(fmt("%s"), [1, [2, [3]]]);
console.log(fmt("%s|%s"), new Point(1, 2), new Plain());
console.log(fmt("%s"), new URL("https://example.com/a?b=1"));
console.log(fmt("%s"), new Date(0));
console.log(fmt("%s"), new Shout("loud"));
console.log(fmt("%s"), new Map([["k", { v: 1 }]]));

// %d %i %f
console.log(fmt("%d|%d|%d|%d"), 42, -0, 1.5, NaN);
console.log(fmt("%d|%d|%d|%d"), "12", "12px", true, null);
console.log(fmt("%d|%d|%d"), undefined, {}, [5]);
console.log(fmt("%d|%i|%f"), Symbol("s"), Symbol("s"), Symbol("s"));
console.log(fmt("%i|%i|%i|%i"), 3.9, -3.9, "42.5abc", -0);
console.log(fmt("%i|%i"), 1e21, "0x1f");
console.log(fmt("%f|%f|%f|%f"), 3.25, "1e3x", -0, "abc");
console.log(fmt("%f|%f"), Infinity, true);

// %j
console.log(fmt("%j"), { a: 1, b: [true, null, "x"] });
console.log(fmt("%j|%j|%j"), "str", 5, [1, 2]);
console.log(fmt("%j"), new Point(3, 4));

// %o %O
console.log(fmt("%O"), nested);
console.log(fmt("%O|%O|%O"), "quoted", 7, -0);
console.log(fmt("%o"), 42);

// %c
console.log(fmt("%cstyled%c text"), "color: red", "font-weight: bold");

// %%
console.log(fmt("100%%"));
console.log(fmt("100%% of %s"), "it");
console.log(fmt("%d%%"), 50);

// missing arguments
console.log(fmt("%s and %s"), "one");
console.log(fmt("%d-%d-%d"), 1, 2);

// excess arguments
console.log(fmt("%s"), "a", "b", 3, { c: 4 });
console.log(fmt("x%sy"), 1, [2], "three");

// unknown specifiers and a trailing %
console.log(fmt("%x %s %y"), "v");
console.log(fmt("50%"), 1);
console.log(fmt("%q"), "a");
console.log(fmt("%s%"), "a");

// a non-string first argument
console.log(5, "%s", "x");
console.log({ a: 1 }, "%d", 2);

// a string holding a `%` as an argument
const anything = new Point(5, 6);
console.log(fmt("[%s] [%s]"), label(), anything);

// arguments held by `any`
const dyn = [new Point(7, 8), { k: { deep: 1 } }, -0, "12px", [1, [2]]];
console.log(fmt("%s|%s|%s|%s|%s"), dyn[0], dyn[1], dyn[2], dyn[3], dyn[4]);
console.log(fmt("%d|%i|%f|%j|%O|%i"), dyn[3], dyn[2], dyn[0], dyn[1], dyn[3], dyn[3]);

// numbers, strings and booleans for every specifier
const nums = [-0.5, -1e21, 5e-7, -5e-7, 1e21, Infinity, -0, 2.5, NaN];
for (const n of nums) {
  console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), n, n, n, n, n, n, n, n);
}
const strs = ["12.5px", " 42 ", "", "0x1f", "a\"b\\c\nd\u0001", "-0"];
for (const s of strs) {
  console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), s, s, s, s, s, s, s, s);
}
for (const b of [true, false]) {
  console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), b, b, b, b, b, b, b, b);
}

// every argument is evaluated before any is converted
let log = [];
class Loud {
  constructor(name) {
    this.name = name;
  }
  toString() {
    log.push("toString " + this.name);
    return "L" + this.name;
  }
  valueOf() {
    log.push("valueOf " + this.name);
    return 7;
  }
  toJSON() {
    log.push("toJSON " + this.name);
    return "J" + this.name;
  }
}
function mk(n) {
  log.push("eval " + n);
  return new Loud(n);
}
function num(n) {
  log.push("evalnum " + n);
  return n;
}
console.log(fmt("%s %s"), mk("a"), mk("b"));
console.log(log.join(", "));
log = [];
console.log(fmt("%j %s %d"), mk("a"), mk("b"), num(3));
console.log(log.join(", "));
log = [];
console.log(fmt("%c%%%s"), mk("a"), mk("b"), mk("c"));
console.log(log.join(", "));
log = [];
console.log(fmt("%d"), mk("a"), mk("b"));
console.log(log.join(", "));

// `%s` of a class with its own `toString()` behind a nullable, a union, an interface, a type
// parameter, and through `any`
class Tag {
  toString() {
    return "TAG";
  }
}
class Sq {
  area() {
    return 4;
  }
  toString() {
    return "SQ";
  }
}
function viaShape(x) {
  console.log(fmt("%s"), x);
}
function viaNull(p) {
  console.log(fmt("%s"), p);
}
function viaUnion(p) {
  console.log(fmt("%s"), p);
}
function viaUndefined(p) {
  console.log(fmt("%s"), p);
}
function viaInterface(n) {
  console.log(fmt("%s"), n);
}
function viaParam(x) {
  console.log(fmt("%s|%j"), x, x);
}
viaNull(new Point(1, 1));
viaNull(null);
viaUnion(new Point(2, 2));
viaUnion("text");
viaUndefined(new Point(3, 3));
viaInterface(new Point(4, 4));
viaInterface(new Tag());
viaShape(new Sq());
viaParam(new Point(5, 5));
viaParam("seven");
const loudAny = new Shout("any");
console.log(fmt("%s"), loudAny);
const symAny = Symbol("q");
console.log(fmt("%d|%i|%f"), symAny, symAny, symAny);
console.log(fmt("%s"), new Uint8Array([1, 2]));

// a program's own `JSON` does not hide `%j`'s
function ownJson() {
  const JSON = 5;
  console.log(fmt("%j|%d"), { a: 1 }, JSON);
}
ownJson();

// a `BigInt` as Node writes a bigint
const big = 123n;
console.log(fmt("%s|%d|%i|%f"), big, big, big, big);

// `%o` and `%O` of a `Date`, also behind a nullable and an `any`
const day = new Date(86400000);
const maybeDay = day;
const anyDay = day;
console.log(fmt("%o|%O|%O|%O"), day, day, maybeDay, anyDay);

// `%j` of what `JSON.stringify` gives `undefined` for, and of a nullable
const noNumber = undefined;
const someNumber = 5;
function optional(x) {
  console.log(fmt("%j|%j"), x, x);
}
// (Not a function: a line whose format string is not a literal prints a function's value.)
console.log(fmt("%j|%j|%j"), noNumber, someNumber, Symbol("s"));
optional();
optional(7);
const anyUndefined = undefined;
const anySymbol = Symbol("t");
console.log(fmt("%j|%j|%j"), anyUndefined, anySymbol, anyNumber());
function anyNumber() {
  return 3;
}
const anySet = new Set([2]);
console.log(fmt("%j|%j|%j"), new Set([1]), anySet, new Map([["k", 1]]).size);
function jsonShape(x) {
  console.log(fmt("%j"), x);
}
jsonShape(new Sq());

// `%s` of a class with `[Symbol.toPrimitive]`, typed and through `any`
class Prim {
  [Symbol.toPrimitive](hint) {
    return hint === "number" ? 11 : "prim";
  }
}
const prim = new Prim();
const anyPrim = new Prim();
console.log(fmt("%s|%s|%d"), prim, anyPrim, prim);

// `%s` of a class with its own `toString()` and a custom inspect: the `toString()`
const custom = Symbol.for("nodejs.util.inspect.custom");
class Both {
  toString() {
    return "both-text";
  }
  [custom]() {
    return "both-inspect";
  }
}
console.log(fmt("%s|%O"), new Both(), new Both());

// `%j` of a value that holds itself, typed and through `any`, a `RegExp`, a type parameter's
// `Set`, an array of a union and a `Map`
class Link {
  constructor() {
    this.next = null;
    this.other = null;
  }
}
const twice = new Link();
twice.next = twice;
twice.other = twice;
const once = new Link();
once.next = once;
const anyTwice = twice;
const anyOnce = once;
console.log(fmt("%j|%j|%j|%j|%j"), anyTwice, anyOnce, twice, once, new Link());
const anyRe = /x/;
const anyRes = [/x/];
console.log(fmt("%j|%j"), anyRe, anyRes);
function jsonOf(x) {
  console.log(fmt("%j"), x);
}
jsonOf(new Set([1]));
jsonOf(3);
const mixed = [new Set([1]), 2];
console.log(fmt("%j|%j"), mixed, new Map([["a", 1]]));

// `%j` calls a `toJSON()` once, also one that returns its own object, and sees what it returns
class SelfJ {
  constructor() {
    this.v = 1;
  }
  toJSON() {
    return this;
  }
}
class SelfJSet {
  constructor() {
    this.s = new Set([1]);
  }
  toJSON() {
    return this;
  }
}
class CycJ {
  toJSON() {
    const l = new Link();
    l.next = l;
    return l;
  }
}
const anySelfSet = new SelfJSet();
const anyPair = [new Set([1]), new SelfJ()];
const anyCyc = new CycJ();
console.log(fmt("%j|%j|%j|%j"), anySelfSet, anyPair, anyCyc, new SelfJ());

// `%j` of an `any` calls a `toJSON()` once, at the top and inside an object
let jsonCalls = 0;
class Data {
  constructor() {
    this.v = 4;
  }
  toJSON() {
    jsonCalls++;
    return { d: this.v };
  }
}
const anyData = new Data();
const anyInside = { inner: new Data() };
console.log(fmt("%j|%j"), anyData, anyInside);
console.log(fmt("toJSON calls ") + jsonCalls);

// non-ASCII
console.log(fmt("é%sü → %d€"), "ñ", 3);
console.log(fmt("日本%s語"), "の");
console.log(fmt("%s"), "🙂", "😀");

// console.error and the other levels
console.error(fmt("err %s %d"), "x", 1);
console.warn(fmt("warn %s"), "y");
console.info(fmt("info %i"), 2.5);
console.debug(fmt("debug %%"));

// #4542: format strings in a constant, a variable, a parameter, a template and a literal type
const fConst = "n=%d";
console.log(fConst, 5);
const fJson = "j=%j %o";
console.log(fJson, { a: [1, "x"] }, "q");
let fVar = "a=%s b=%j";
console.log(fVar, "x", [1, { k: "v" }]);
fVar = "no specifiers";
console.log(fVar, "x", [1, { k: "v" }]);

function withParam(p, v) {
  console.log(p, v);
}

withParam("p=%i", 2.7);
withParam("plain", 3);
withParam("%%", 4);
const pct = "%";
console.log(`${pct}s-%d`, "t", 4);
const litType = "%s!";
console.log(litType, "lit-type");
console.log(fmt("100%%"));
console.log(fmt("%s"));
console.log(fmt("%s"), undefined);
console.error(fConst, 6);

// with no specifier, the arguments print as their types do
console.log(fmt("none"), new Point(1, 2), { a: [1, { b: { c: { d: 1 } } }] }, "s", -0, null);
console.log(fmt("none"), undefined, [1, 2, 3], new Map([["k", 1]]));
// with one, the arguments it leaves print as Node inspects them
console.log(fmt("%s:"), "k", new Plain(), { a: [1, { b: { c: { d: 1 } } }] }, "s", -0, null);
console.log(fmt("%d:"), 1, undefined, [1, 2, 3], new Map([["k", 1]]), new Date(0));

// the format string and every argument are evaluated once, in order, before any is converted
function fmtLog(s) {
  log.push("fmt " + s);
  return s;
}

log = [];
console.log(fmtLog("%s %s"), mk("a"), mk("b"));
console.log(log.join(", "));
log = [];
console.log(fmtLog("%j %d"), mk("a"), num(3), mk("c"));
console.log(log.join(", "));
log = [];
console.log(fmtLog("nothing"), mk("a"), num(3));
console.log(log.join(", "));

// a first argument that may hold a string: formatted when it holds one
const anyFmt = "any=%d";
console.log(anyFmt, 7);
const anyNum = 5;
console.log(anyNum, "%s", "x");
const anyObj = { f: "%s" };
console.log(anyObj, "%s", "x");
const unknownFmt = "k=%i";
console.log(unknownFmt, 3.7);

function maybe(s) {
  return s;
}

console.log(maybe("m=%s"), "y");
console.log(maybe(null), "%s", 1);
const notGiven = undefined;
console.log(notGiven, "%s", 1);

function either(x) {
  console.log(x, "%s", "e");
}

either("u=%s");
either(9);

// format strings in a field, an element, a generic function, after an await; an argument
// that assigns the format string's variable
class Holder {
  f = "h=%d";
}

function gen(x, f) {
  console.log(f, x);
}

async function later() {
  return 4;
}

async function main2() {
  const f = "await=%d";
  console.log(f, await later());
}

let s = "s=%s";
console.log(s, (s = "changed"));
console.log(s, 1);
const h = new Holder();
console.log(h.f, 3);
gen([1, 2], "g=%j");
gen(new Holder(), "g=%s");
const args = [1, 2];
const sp = "%d+%d";
main2();
const arr = ["a=%s", "b=%d"];
for (const a of arr) {
  console.log(a, 5);
}
console.log(arr[0], "x", "y");
const tenBig = 10n;
const bf = "%s %d %i";
console.log(bf, tenBig, tenBig, tenBig);

// numbers, strings, booleans, nullables and unions of them for every specifier, and left over
function nothingNumber() {
  return undefined;
}

function textOrNumber(s) {
  return s ? "t\n'q'" : -0;
}

const noNum = nothingNumber();
const noText = maybe(null);
console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), noNum, noNum, noNum, noNum, noNum, noNum, noNum, noNum);
console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), noText, noText, noText, noText, noText, noText, noText, noText);
for (const s of [true, false]) {
  const u = textOrNumber(s);
  console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), u, u, u, u, u, u, u, u);
  console.log(fmt("%s:"), u, u, noNum, noText, 7, true, "end");
}

// integers
const k = -5;
const u = 200;
console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), k, k, k, k, k, k, k, k);
console.log(fmt("%s|%d|%i|%f|%j|%o|%O|%c|"), u, u, u, u, u, u, u, u);
console.log(fmt("%d:"), k, u);

// A module-level `let` a function assigns holds what it was given, not its initializer.
let lineFmt = "%s!";
let seen = "";
const update = (v) => {
  lineFmt = "%s?";
  seen = v;
};
update("last");
console.log(lineFmt, "q");
console.log(seen, 1);
