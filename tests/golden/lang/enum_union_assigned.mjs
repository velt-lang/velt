var Kind = /*#__PURE__*/ function(Kind) {
    Kind["Text"] = "text";
    Kind["Num"] = "num";
    return Kind;
}(Kind || {});
var Lv = /*#__PURE__*/ function(Lv) {
    Lv[Lv["Lo"] = 1] = "Lo";
    Lv[Lv["Hi"] = 2] = "Hi";
    return Lv;
}(Lv || {});
const f = (k)=>"K" + k;
const fl = (l)=>"L" + l;
const fs = (ks)=>ks.join();
const id = (x)=>x;
const fo = (o)=>o.k;
const other = ()=>"zz";
{
    const whole = "text";
    const z = whole;
    const o = {
        k: whole
    };
    const g = ()=>whole;
    console.log(f(whole), f(z), f(id(whole)), fs([
        whole
    ]), fo(o), fo({
        k: whole
    }), g());
    console.log(whole.length, whole + "!", whole.toUpperCase(), whole[0], [
        ...whole
    ].length, whole === "text", typeof whole);
}{
    let x = "text";
    console.log(f(x));
    x = "num";
    console.log(f(x));
    if (other() === "zz") {
        x = "text";
    }
    console.log(f(x));
    x = "other";
    console.log(x.length, x === "text");
    x += "!";
    console.log(x);
}{
    const c = other() === "zz";
    const x = c ? "text" : "num";
    const n = x;
    const u = "num";
    console.log(f(x), f(n), f(u));
}{
    const y = 2;
    console.log(fl(y), y + 1, -y, [
        1,
        2,
        3
    ][y], y.toFixed(1));
    let w = 1;
    w = 2;
    console.log(fl(w));
    w += 1;
    console.log(w);
    w = 1;
    w++;
    console.log(w);
}{
    let late = "text";
    for(let i = 0; i < 2; i++){
        console.log(late);
        late = "loop" + i;
    }
    const set = ()=>{
        late = "set";
    };
    set();
    console.log(late, late.length);
}const tested = (x, o)=>{
    if (x !== "text" || o.a !== "num" || o.n !== 2) {
        return "none";
    }
    const y = [
        x,
        o.a
    ];
    let c = "num";
    c = x;
    return fo({
        k: x
    }) + fo({
        k: o.a
    }) + y.join() + c + fl(o.n) + f(x);
};
console.log(tested("text", {
    a: "num",
    n: 2
}), tested("q", {
    a: "num",
    n: 2
}));
class Doc {
    k = "text";
    change() {
        this.k = "other";
    }
    go() {
        if (this.k === "text") {
            this.change();
            return "now " + this.k;
        }
        return "-";
    }
}
console.log(new Doc().go());
let total = 1;
total += 2;
total |= 1;
total *= 2;
console.log(total, total & 2, ~1, +2, 1 << 2, 2 ** 2, "text" + 1, "num" + true);
