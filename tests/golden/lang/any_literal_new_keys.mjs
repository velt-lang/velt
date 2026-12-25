// check: no leaks
// An object literal whose own type is `any` takes new properties and deletes: through the
// variable, a function, a field, an array's element and a returned value, by a name, a string and a
// number. It stopped with a `TypeError` (#1364). Node twin: any_literal_new_keys.mjs.
const o = {};
o.a = 1;
o.b = "x";
console.log(o, Object.keys(o), JSON.stringify(o), "a" in o, o.zz);
const p = { a: 1 };
p.b = 2;
p.a += 5;
p.b++;
console.log(p, p.a + p.b);
delete p.a;
console.log(p, "a" in p, Object.keys(p).length);
const q = { x: 1, y: { z: 2 } };
q.y.w = 3;
q["v v"] = 4;
console.log(q, q.y);
for (const k in q)
    console.log(k, q[k]);
const s = { ...q, n: null };
s.extra = undefined;
console.log(s, Object.entries(s).length);
function add(o, k, v) { o[k] = v; return o; }
const r = add({ a: 1 }, "k", [1, 2]);
console.log(r);
class Box {
    data = {};
    items = [];
    put(k, v) { this.data[k] = v; this.items.push({ k, v }); }
}
const b = new Box();
b.put("p", 1);
b.put("q", { deep: true });
console.log(b.data, b.items);
b.items[0].seen = true;
console.log(b.items);
function mk() { return { id: 1 }; }
const m = mk();
m.name = "n";
m.f = (x) => x * 2;
console.log(m.f(4), m.name, Object.keys(m));
function kinds() {
    const e = {};
    e[1] = "one";
    e[0] = "zero";
    e[1.5] = null;
    console.log(e, Object.keys(e), e[1], e[7], 0 in e);
    delete e[0];
    e[1]++;
    console.log(e);
    const cnt = {};
    for (const ch of "hello")
        cnt[ch] = (cnt[ch] || 0) + 1;
    cnt.h++;
    cnt.h += 2;
    cnt.zz ??= 5;
    cnt.l ||= 3;
    console.log(cnt, `${cnt}`, cnt + "");
    const nested = {};
    nested.a = {};
    nested.a.b = {};
    nested.a.b.c = 1;
    console.log(JSON.stringify(nested));
    const same = nested;
    same.k = 2;
    console.log(same === nested, Object.keys(nested), new Set([same, nested]).size);
    const { k, ...rest } = nested;
    console.log(k, rest);
    const f = { n: 2, get: function () { return this.n; } };
    f.more = 1;
    console.log(f.get(), typeof f);
    const m = f;
    m.w = 3;
    console.log(f.w);
    try {
        f.q.r = 1;
    }
    catch (err) {
        console.log(err.message);
    }
}
kinds();
// A field deleted and written again comes last, after the keys added before.
const again = { a: 1, b: 2, c: 3 };
delete again.b;
again.z = 1;
again.b = 4;
again.y = 2;
console.log(again, JSON.stringify(again), { ...again });
delete again.z;
again.z = 5;
delete again.a;
delete again.b;
again.b = 6;
again.a = 7;
console.log(Object.entries(again));
const copied = { ...again, q: 1 };
delete copied.y;
copied.y = 8;
console.log(copied);
for (const key in copied) {
    console.log(key, copied[key]);
}
export {};
