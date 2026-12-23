// Node twin of string_index_variables.velt.
const s = "ab";
function count(t) {
    let n = 0;
    let c = t[0];
    while(c !== undefined){
        n++;
        c = t[n];
    }
    return n;
}
console.log(count(""), count("abc"));
let n = 0;
while(s[n] !== undefined && n < 9){
    n++;
}
console.log(n);
const first = (t)=>t[0]?.toUpperCase() ?? "?";
console.log(first(""), first("x"));
const c = s[7];
const d = s[0];
console.log(c, d, c === undefined, d === undefined, c ?? "none", d ?? "none", typeof c, typeof d);
console.log(`${c}${d}`, "x" + c, [
    c,
    d
], {
    c,
    d
}, JSON.stringify({
    c,
    d
}), c?.length, d?.length);
if (!c) {
    console.log("no c");
}
const show = ()=>console.log(c, d, c === undefined);
show();
const [x, , y] = "pq";
const [e] = "";
console.log(x, y, e, y === undefined, x === undefined, e ?? "empty");
const [p = "dflt", q = "dq"] = "z";
console.log(p, q);
let w = s[0];
w = "";
console.log(w === undefined, `[${w}]`);
let r = s[1];
const set = ()=>{
    r = "";
};
set();
console.log(r === undefined, `[${r}]`);
class P {
    src;
    pos = 0;
    constructor(src){
        this.src = src;
    }
    peek() {
        return this.src[this.pos];
    }
    digits() {
        let out = "";
        let ch = this.src[this.pos];
        while(ch !== undefined && ch >= "0" && ch <= "9"){
            out += ch;
            this.pos++;
            ch = this.src[this.pos];
        }
        return out;
    }
}
const ps = new P("42x");
console.log(ps.digits(), ps.peek());
console.log(new P("42").digits(), new P("").peek());
let j = 0;
while(s[j] < "z"){
    j++;
}
console.log(j);
const str = s[0];
const up = str.toUpperCase();
const len = s[0]?.length;
console.log(up, len);
function g(z) {
    return z;
}
console.log(g(s[0]), g(d), g(s[0]?.toUpperCase()));
switch(c){
    case "a":
        console.log("a");
        break;
    default:
        console.log("default");
}
const xs = [
    "q"
];
console.log(xs[4] === null, xs[4] === undefined, xs[4] == null);
const maybe = "xyz";
const nil = null;
console.log(maybe?.[0], maybe?.[9], maybe?.[9] ?? "none", maybe?.[9] === undefined, nil?.[0]);
console.log(n > 5 ? s[n] : "x", n < 5 ? s[n] : "x", (n < 5 ? s[n] : "x") ?? "none");
console.log(Number(s[7]), Number("42"[0]));
