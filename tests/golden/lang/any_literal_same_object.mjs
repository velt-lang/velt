// check: no leaks
// An object literal held as an `any`, in a program that writes keys through `any` which it lacks, is
// one object wherever it goes (#6579): a write through a declared type reaches it, and `===`, `Set`,
// `WeakMap` and `indexOf` find it.
class Zed {
    flag = 0;
}
const zz = new Zed();
zz.flag = 1;
function bump(p) {
    p.id++;
}
class Keeper {
    last = null;
    put(p) {
        const same = p === this.last;
        this.last = p;
        p.id += 10;
        return same;
    }
}
const f = bump;
const o = { id: 1 };
f(o);
console.log(o.id);
o.name = "n";
f(o);
const k = new Keeper();
console.log(k.put(o), k.put(o), o);
const g = {};
g.id = 1;
bump(g);
bump(g);
console.log(g, k.last === g, k.last === o);
const seen = new Set();
function first(p) {
    if (seen.has(p)) {
        return false;
    }
    seen.add(p);
    return true;
}
console.log(first(o), first(o), first(g), seen.size);
const names = new WeakMap();
names.set(g, "g");
console.log(names.get(g), names.get(o));
const list = [o, g];
console.log(list.indexOf(g), list.includes(o), list[0] === o);
const back = (p) => p;
console.log(back(g) === g);
// Numbers and keys made at run time.
const memo = {};
function fib(n) {
    if (n < 2) {
        return n;
    }
    if (memo[n] !== undefined) {
        return memo[n];
    }
    return (memo[n] = fib(n - 1) + fib(n - 2));
}
console.log(fib(30), Object.keys(memo).length, memo[10]);
const groups = {};
for (const w of ["pear", "plum", "fig"]) {
    (groups[w[0]] ??= []).push(w);
}
console.log(groups);
export {};
