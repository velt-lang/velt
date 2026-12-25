// Node twin of keyof_class.velt: prints its .out.

class Point {
    x = 1;
    y = 2;
    p = 3;
    #z = 5;
    static s = 6;
    tag = "t";
    norm() {
        return this.x + this.#z + this.p;
    }
    get len() {
        return this.x;
    }
    set len(v) {
        this.x = v;
    }
}
class P3 extends Point {
    z = 9;
    norm() {
        return 1;
    }
    extra() {}
}
const k = "x";
const all = [
    "x",
    "y",
    "tag",
    "norm",
    "len"
];
const k3 = "z";
const inherited = "tag";
console.log(k, all, k3, inherited);
function read(p, key) {
    return p[key];
}
function write(p, key, v) {
    p[key] = v;
}
const p = new Point();
write(p, "y", 8);
console.log(read(p, "x"), read(p, "y"));
const labels = {
    x: "X",
    y: "Y",
    tag: "T",
    norm: "N",
    len: "L"
};
console.log(labels.norm, labels[k]);
class Box {
    value;
    count;
    constructor(value, count){
        this.value = value;
        this.count = count;
    }
    map() {}
}
const bk = "count";
console.log(bk);
class Empty {
}
const none = [];
console.log(none.length);
function isKey(s) {
    return s === "x" || s === "norm";
}
console.log(isKey("x"), isKey("z"));
class Late {
    field = "b";
}
class Later {
    b = 1;
    c() {}
}
console.log(new Late().field);
const flags = {
    x: true,
    len: false
};
console.log(flags);
function get(o, q) {
    return o[q];
}
console.log(get(p, "x"), get(new P3(), "z"));
