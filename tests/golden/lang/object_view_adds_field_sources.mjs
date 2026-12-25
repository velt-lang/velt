function mk() {
    return {
        n: 1,
        m: 2,
        run () {
            return this.n;
        }
    };
}
function o1(x) {
    x.t1 = "1";
}
function o2(x) {
    x.t2 = "2";
}
function o3(x) {
    x.t3 = "3";
}
function o4(x) {
    x.t4 = "4";
}
function o5(x) {
    x.t5 = "5";
}
function o6(x) {
    x.t6 = "6";
}
function o7(x) {
    x.inner.t7 = "7";
}
const a = {
    a: 1
};
o1(a);
o2(a);
o3(a);
o4(a);
o5(a);
o7({
    inner: a
});
console.log(JSON.stringify(a), a.t5);
const s = mk();
o6(s);
o3(s);
o5(s);
console.log(Object.keys(s).join(), s.t6, s.t3);
const log = [];
const xs = [
    {
        a: 1
    },
    {
        a: 2
    }
];
xs[0].extra = [
    "e"
];
xs[1].extra = [
    "f"
];
function pick(i) {
    log.push("p" + i);
    return xs[i];
}
function mut() {
    xs[0].a = 50;
    return {
        b: 2
    };
}
console.log(Object.assign({
    z: 1
}, pick(0), pick(1)));
console.log(Object.assign({}, xs[0], pick(1)));
console.log(Object.assign({
    z: 1
}, xs[0], mut()));
const same = xs[0];
console.log(Object.assign({
    z: 1
}, same, same));
console.log(Object.assign({
    z: log.length
}, pick(0), {
    y: log.length
}), log.join());
