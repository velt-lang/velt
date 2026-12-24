function withThis() {
    return {
        n: 1,
        inc () {
            this.n += 1;
            return this.n;
        }
    };
}
function numbers() {
    return {
        n: 5,
        inc () {
            return 6;
        }
    };
}
function getter() {
    let k = 1;
    return {
        get n () {
            return k;
        },
        inc () {
            k += 1;
            return k;
        }
    };
}
function sub() {
    return {
        n: 7,
        tag: "s",
        inc: ()=>8
    };
}
function provide(c, v) {
    const x = c;
    (x.provides ??= new Map()).set("k", v);
}
function inject(c) {
    return c.provides?.get("k") ?? -1;
}
function show(what, c) {
    const keys = [
        "provides",
        "note",
        "n",
        "inc",
        "toString",
        "other"
    ];
    console.log(what, inject(c), keys.filter((k)=>k in c).join());
    provide(c, 3);
    console.log(inject(c), c.inc(), c.n, "provides" in c, "note" in c, Object.keys(c).join());
    const x = c;
    x.note = "x";
    console.log(x.note, keys.filter((k)=>k in c).join(), JSON.stringify(c));
    delete x.note;
    console.log(x.note, "note" in c, Object.keys({
        ...c
    }).join());
}
show("withThis", withThis());
show("numbers", numbers());
show("getter", getter());
show("sub", sub());
const one = withThis();
const two = withThis();
function own(c) {
    return "provides" in c;
}
provide(one, 1);
console.log(own(one), own(two));
