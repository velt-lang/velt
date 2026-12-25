// Arrays of only `null` and `undefined` in a literal that becomes an `any` take any value later: by
// index, `push`, `unshift` and `splice`, printed and as JSON. Expected output: Node's.
const o = { l: [null], u: [undefined], m: [undefined, null], n: [[null], [undefined]] };
function write() {
    o.l[0] = 5;
    o.u[0] = "s";
    o.m[1] = { a: 1 };
    o.n[0][0] = true;
    console.log(o.l[0], o.l, o.u, o.m, o.n, JSON.stringify(o));
    o.l.push(6);
    o.l.push(null);
    o.l.unshift("first");
    o.u.splice(0, 1, 1, 2);
    o.n.length = 1;
    console.log(o.l, o.l.length, o.u, o.n, JSON.stringify(o));
}
write();
const t = [null, null];
t[1] = 2;
const g = [null];
g[0] = 1;
g.push(2);
console.log(t, g);
