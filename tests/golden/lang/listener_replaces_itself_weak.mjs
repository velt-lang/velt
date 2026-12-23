// The functions of listener_replaces_itself.velt in a program with weak references, where the count
// of what a function captured may say that it is held weakly (#5501).
class Key {
    n;
    f = null;
    constructor(n) {
        this.n = n;
    }
}
class T {
    cb = null;
    ls = [];
}
const names = new WeakMap();
function make(s, k) {
    const text = (s + " ").repeat(8);
    return (x) => {
        x.cb = null;
        x.ls = [];
        k.n++;
        return text + "zz".repeat(20).length + k.n + names.get(k)();
    };
}
function main() {
    const t = new T();
    for (let i = 0; i < 3; i++) {
        const k = new Key(i);
        names.set(k, () => k.n * 2);
        k.f = () => k.n;
        t.cb = make("w" + i, k);
        const keep = i === 1 ? t.cb : null;
        console.log(t.cb(t), t.cb === null, keep === null ? "-" : keep(t), k.f());
        t.ls.push(make("e" + i, k));
        console.log(t.ls[0](t), t.ls.length);
    }
}
main();
