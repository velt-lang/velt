const made = new Proxy({
    a: 1
}, {});
function set(s, n) {
    s.height = n;
}
const small = {
    height: 5,
    deep: 1
};
const m = small;
const st = m;
console.log(st);
set(st, 7);
console.log(small.height, made.a);
function make() {
    return {
        height: 6,
        deep: 2
    };
}
function narrow() {
    return make();
}
const from = narrow();
console.log(JSON.stringify(from), Object.keys(from).join());
class Holder {
    m;
    constructor(o){
        this.m = o;
    }
    get style() {
        return this.m;
    }
}
const holder = new Holder({
    height: 1,
    deep: 3
});
holder.style.height = 9;
console.log(holder.style, holder.m.height);
const list = [
    make(),
    make()
];
for (const one of list){
    const s = one;
    s.height = 8;
    console.log(s);
}
async function later() {
    return make();
}
later().then((one)=>{
    const s = one;
    console.log(s);
});
