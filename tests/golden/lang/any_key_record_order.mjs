const log = [];
class K {
    s;
    constructor(s){
        this.s = s;
    }
    toString() {
        log.push("key " + this.s);
        return this.s;
    }
}
const r = {
    a: 1
};
function rec() {
    log.push("rec");
    return r;
}
function key(s) {
    log.push("mk " + s);
    return new K(s);
}
function val(n) {
    log.push("val");
    return n;
}
function flush(w) {
    console.log(w, log.join(" | "));
    log.length = 0;
}
rec()[key("a")];
flush("read");
rec()[key("a")] = val(2);
flush("write");
rec()[key("b")] = 2;
flush("write lit");
rec()[key("a")] += val(3);
flush("compound");
rec()[key("a")]++;
flush("update");
rec()[key("c")] ??= val(4);
flush("??= missing");
rec()[key("c")] ??= val(5);
flush("??= there");
rec()[key("c")] ||= val(6);
flush("||=");
rec()[key("c")] &&= val(7);
flush("&&=");
delete rec()[key("c")];
flush("delete");
Object.hasOwn(rec(), key("a"));
flush("hasOwn");
console.log(r);
let k = 1;
r[k] = k = 5;
console.log(r, k);
const x = r[k] = 8;
console.log(x, r[5]);
