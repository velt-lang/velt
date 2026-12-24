function isServer(key) {
    return typeof key === "function" && ("__stamp" in key || "__key" in key);
}
const conv = () => 5;
const back = conv;
console.log(back(), isServer("a"), isServer(() => 1), isServer(back));
const stamped = Object.assign(() => "b", { __key: "k" });
const held = stamped;
const same = held;
const other = held;
console.log("__key" in same, "__key" in other, "nope" in other, isServer(held), isServer(same), isServer(other), same(), other());
console.log(same === held, other === held, other.__key);
const written = () => 1;
const before = written;
written.__stamp = true;
console.log(isServer(before), isServer(written));
delete written.__stamp;
console.log(isServer(before));
const list = [held, () => 1, stamped];
console.log(list.map((f) => isServer(f)).join(), list.map((f) => isServer(f)).join());
const byName = new Map([
    ["a", Object.assign((x) => x, { __key: "k" })],
    ["b", (x) => x],
]);
for (const [name, f] of byName) {
    const typed = f;
    console.log(name, "__key" in typed, typed(3));
}
const raw = {
    key: Object.assign(() => 1, { __key: "q" }),
    run: Object.assign(() => 2, { __stamp: 1 }),
};
const options = raw;
console.log(options.key !== undefined && isServer(options.key), "__stamp" in options.run, "__key" in options.run);
class Holder {
    fn;
    constructor(f) {
        this.fn = f;
    }
    has() {
        return "__key" in this.fn;
    }
}
console.log(new Holder(Object.assign(() => 1, { __key: 1 })).has(), new Holder(() => 1).has());
async function load() {
    return 1;
}
const server = Object.assign(load, { __stamp: true });
const call = server;
console.log("__stamp" in call);
call().then((v) => console.log(v));
function job(n) {
    return { run: () => n, name: "job" + n };
}
function nested(n) {
    const o = { inner: { job: job(n) } };
    return "__stamp" in o.inner.job.run;
}
function named(n) {
    const o = job(n);
    const has = "__stamp" in o.run;
    return o.name + has;
}
function first(n) {
    const pair = [() => n, "s" + n];
    return "__stamp" in pair[0];
}
console.log(nested(1), named(2), first(3));
