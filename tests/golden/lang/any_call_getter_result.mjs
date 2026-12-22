// A function whose result is an interface value, as an object literal with a getter is, called
// through `any`: the result is the object itself (#5483).
function serve(k) { return { get st() { return k; } }; }
const c = { use: serve };
const r = c.use('k');
console.log(r.st);
class A { n = 1; go() { return this.n; } }
const inst = new A();
const e = { mk: () => inst, m: inst, lit: () => ({ n: 2, go() { return this.n + 1; } }), opt: (b) => b ? inst : null, arr: () => [inst] };
console.log(e.mk().go(), e.mk() === inst, e.m.go(), e.lit().go(), e.opt(true).n, e.opt(false), e.arr()[0].go());
e.mk().n = 5; console.log(inst.n, e.mk() instanceof A);
function serve2(k) { let v = 0; return { get st() { return k; }, get value() { return v; }, set value(x) { v = x; }, bump() { v++; }, plain: 4 }; }
const c2 = { use: serve2 };
const r2 = c2.use('k');
r2.bump(); console.log(r2.st, r2.value, r2.plain); r2.value = 9; console.log(r2.value, 'st' in r2, Object.keys(r2).join());
class P { mk(k) { return { get st() { return k + '!'; } }; } async am(k) { return { get st() { return k; } }; } }
const p = new P(); console.log(p.mk('z').st);
async function main() { const q = await p.am('y'); console.log(q.st); }
main();
