function mk() {
    return {
        n: 1,
        inc () {
            this.n += 1;
            return this.n;
        }
    };
}
const c = mk();
console.log(Object.keys(c).join(), Object.hasOwn(c, "tag"), Object.hasOwn(c, "n"));
c.tag = "t";
console.log(Object.keys(c).join(), "tag" in c, Object.hasOwn(c, "tag"));
for(const k in c){
    console.log(k);
}
console.log(Object.keys(mk()).join());
const xs = [
    {
        a: 1
    }
];
xs[0].extra = [
    "e"
];
console.log(Object.assign({
    z: 1
}, xs[0]));
console.log({
    z: 1,
    ...xs[0]
});
const o = {
    b: 1
};
const x = o;
console.log(x.data, x.u, x.o, x.sn, x.sn === undefined, x.sn === null);
o.tag = "t";
console.log(o.tag, JSON.stringify(o));
o.data = {
    k: 1
};
o.u = 5;
o.o = [
    1
];
o.sn = null;
const y = o;
console.log(y.data.k, y.u, y.o, y.sn, y.sn === undefined, y.sn === null);
y.sn = "s";
y.data = undefined;
console.log(o.sn, y.data, "data" in o, JSON.stringify(o));
y.sn = undefined;
console.log(y.sn, y.sn === undefined, y.sn === null, "sn" in o);
