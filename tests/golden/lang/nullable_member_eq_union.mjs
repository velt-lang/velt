const n = 3;
const s = "a";
const xs = [3, "a", true, NaN];
const e = 3;
const sn = "a";
console.log(n === xs[0], xs[1] === s, s === xs[2], n !== xs[1], e === n, n === e, sn === xs[1], sn === e, sn === s, n === sn, s === e);
const z = null;
const zu = undefined;
const ze = null;
console.log(z === xs[0], z === ze, z === zu, z == zu, z != zu, ze == zu, ze === zu);
class A {
    id = 1;
}
class B {
    q = 1;
}
const a = new A();
const pa = a;
const ab = [a, new B(), new A()];
const ub = ab[1];
console.log(pa === ab[0], pa === ab[2], ab[1] === ub, ub === ab[0], [1, 2].indexOf(1));
const m = new Map([["k", a]]);
console.log(m.get("k") === ab[0], ab[0] === m.get("z"), ab.filter((x) => x === m.get("k")).length);
const l = "a";
const la = "a";
console.log(la === l, l === la, l !== la);
class Fe {
    kind = "f1";
}
class De {
    kind = "d";
}
const fds = [new Fe(), new De()];
const f1 = fds[0];
const n1 = fds[0];
console.log(f1 === fds[0], fds[0] === f1, f1 !== fds[1], n1 === fds[0], n1 == fds[1], f1 === n1);
const u1 = fds[0];
console.log(u1 === f1, f1 === u1, u1 === n1);
