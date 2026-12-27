class C {
    e = { key: "k", value: 0, note: "n" };
}
class Outer {
    inner = new C();
}
const log = [];
function traced(x, name) {
    return new Proxy(x, {
        get(t, k, r) {
            log.push(`${name}.${String(k)}`);
            return Reflect.get(t, k, r);
        },
    });
}
const c = traced(new C(), "c");
const d = { ...c.e, value: 9 };
console.log(d.value, d.key, d.note, log.join());
log.length = 0;
const { key, ...rest } = c.e;
console.log(key, rest.value, rest.note, log.join());
log.length = 0;
c.e = { ...c.e, note: "m" };
console.log(c.e.note, log.join());
log.length = 0;
const o = traced(new Outer(), "o");
const both = { ...o.inner.e, ...c.e };
console.log(both.note, log.join());
const parsed = { key: "q", value: 4, note: "", more: true };
const seen = parsed;
console.log(seen.key, seen.value);
export {};
