// Type arguments that hold a member of `P & { extra?: string }` in another form: read with several
// type arguments of the same object, by subclasses and accessors, unions, options and maps, in
// async functions, and written through an interface value. Expected output: Node's.
function read(props) {
    return props.extra;
}
console.log(read({ extra: "x" }), read({ extra: "x" }), read({ extra: "x" }), read({ extra: "x" }));
const f = read({ extra: "x" });
const g = read({ extra: "x" });
console.log(f?.length, typeof g);
class C {
    extra = "c";
}
class D extends C {
    extra = "d";
}
class E2 {
    get extra() {
        return "acc";
    }
}
class E3 {
    hidden = 1;
    get extra() {
        return "acc" + this.hidden;
    }
}
function text(props) {
    return props.extra;
}
const cs = [new C(), new D()];
for (const c of cs) {
    console.log(text(c));
}
console.log(text(new E2()));
console.log(text(new E3()));
function r(x) {
    return x.extra;
}
console.log(r({ k: "a", extra: 1 }), r({ k: "b", extra: "s" }), r({ k: "c", extra: true }));
function i(x) {
    x.items.push(9);
    return x.items.length;
}
const v = { t: "y", items: [1] };
console.log(i(v), v.items);
function u(x) {
    return x?.extra ?? "nil";
}
console.log(u(null), u({ s: 1, extra: "q" }));
function m(m) {
    return m.get("a")?.extra ?? "nil";
}
console.log(m(new Map([["a", { s: 1, extra: "mm" }]])), m(new Map()));
function set(props) {
    props.n = 5;
    return props.n;
}
const shape = {
    extra: "m",
    n: 1,
    area() {
        return this.n;
    },
};
console.log(set(shape), shape.n, shape.area());
async function run(props) {
    const a = await (props.load?.() ?? Promise.resolve("none"));
    await Promise.resolve();
    const f = () => props.extra;
    return a + (f() ?? "-") + (props.extra ?? "+");
}
async function main() {
    console.log(await run({ s: 1, load: async () => "L", extra: "E" }));
    console.log(await run({ s: 1 }));
    console.log(await run({ extra: "R" }));
    console.log(await run({ extra: "q" }));
    const rs = await Promise.all([1, 2].map((i) => run({ i, extra: `x${i}` })));
    console.log(rs);
}
main();
