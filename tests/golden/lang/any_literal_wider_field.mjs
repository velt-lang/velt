// The Node twin of tests/golden/lang/any_literal_wider_field.velt; its .out is what Node 22 prints.
// check: no leaks
// A field of an object literal held as `any` takes a value of another type written through a type
// the object is seen at (#6861): one object, as in Node.
function clear(e) {
    e.v = null;
}
const source = { v: "old" };
const view = source;
source.v = "new";
console.log(view.v);
view.v = null;
console.log(source.v, source);
source.v = "again";
console.log(view.v);
// Given to a function, and cast.
const given = { v: "a", id: 1 };
clear(given);
console.log(given);
const cast = given;
cast.id = "one";
cast.v = "b";
console.log(given.v, given.id, JSON.stringify(given));
// Lists: `string[]` and one text or many.
const list = { v: ["old"] };
const names = list;
names.v = ["new"];
list.v.push("more");
console.log(names.v, list.v);
names.v = null;
console.log(list.v);
const some = { v: ["old"] };
const one = some;
one.v = "text";
console.log(some.v, one.v);
// Within an object, an array and an array of literals.
const deep = { user: { age: 1 }, rows: [{ n: 1 }, { n: 2 }] };
const typed = deep;
typed.user.age = "two";
typed.rows[1].n = null;
console.log(deep.user.age, deep.rows[1].n, deep);
const items = [{ k: 1 }, { k: 2 }];
const rows = items;
for (const r of rows) {
    r.k = false;
}
console.log(items);
const held = { shape: { kind: "dot", x: 1 }, last: { x: 1 } };
const drawn = held;
drawn.last.x = 5;
console.log(held.last.x);
drawn.shape = { kind: "text", s: "hi" };
drawn.last = null;
console.log(held.shape, held.last, drawn.shape.kind);
// Instances and functions.
const made = { at: new Date(5), run: (n) => n + 1 };
const opt = made;
opt.at.setTime(9);
console.log(made.at.getTime(), opt.at === made.at, opt.run(1));
opt.run = (n) => n * 10;
opt.at = null;
console.log(made.at, made.run(4));
// A field written `null`, at a type that may be a function.
const empty = { done: null, n: 1 };
const task = empty;
task.n = 2;
console.log(empty.n, task.done === null);
task.done = () => "done";
console.log(empty.done(), task.done());
// An enum's member and a text.
var Level;
(function (Level) {
    Level[Level["Low"] = 0] = "Low";
    Level[Level["High"] = 1] = "High";
})(Level || (Level = {}));
const logged = { level: Level.Low, n: 1 };
const log = logged;
log.level = "all";
console.log(logged.level, log.level);
log.level = Level.High;
console.log(logged.level, log.level === Level.High);
function load(raw) {
    const c = raw;
    c.host = "localhost";
    c.tags = null;
    return c;
}
const raw = { retries: 3, host: "", tags: ["a"] };
const config = load(raw);
console.log(raw.host, config.tags);
raw.retries = 4;
console.log(config.retries);
// Printed whole, and its entries.
const whole = { v: "old" };
const clearing = whole;
clearing.v = null;
console.log(whole);
const listed = { v: "old", n: 1 };
const entry = listed;
entry.v = null;
console.log(Object.entries(listed));
// A read above the write, of an object of an earlier call or round.
const keep = [];
function again() {
    if (keep.length > 0)
        console.log("kept", keep[0].kept);
    const o = { kept: "old" };
    keep.push(o);
    const e = o;
    e.kept = null;
}
again();
again();
let prev = null;
for (let i = 0; i < 3; i++) {
    if (prev !== null)
        console.log("round", prev.round);
    const o = { round: "r" + i };
    const e = o;
    e.round = null;
    prev = o;
}
// The shorthand form, and an optional field set to undefined.
const v = 1;
const short = { v, w: "x" };
const wide = short;
wide.v = "text";
wide.w = undefined;
console.log(short.v, short.w, "w" in short);
// A literal's field no wider write reaches keeps its type.
const plain = { total: 2 };
const sum = plain;
sum.total += 3;
console.log(plain.total);

// Through a type whose field is an `any` or an `unknown`.
const loose = { v: 1, u: "u", k: 2 };
const free = loose;
free.v = "s";
free.u = null;
free.k = 3;
console.log(loose.v, loose.u, loose);
