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
var Mode = /*#__PURE__*/ function(Mode) {
    Mode[Mode["A"] = 0] = "A";
    Mode[Mode["B"] = 1] = "B";
    return Mode;
}(Mode || {});
function box(value) {
    return {
        value,
        get () {
            return this.value;
        }
    };
}
function cache(b, v) {
    b.cached = v;
}
function cached(b) {
    return b.cached;
}
const num = box(1);
const str = box("s");
cache(num, 5);
cache(str, "five");
console.log(cached(num), cached(str), cached(box(2)), num.get(), str.get());
const marks = one;
marks.kind = "y";
marks.id = 4;
marks.mode = 1;
const again = one;
console.log(again.kind, again.id, again.mode, again.mode === 1);
