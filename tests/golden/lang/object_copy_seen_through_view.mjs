const px = new Proxy({
    a: 1
}, {});
console.log(px.a);
function three() {
    const small = {
        height: 5,
        deep: 1
    };
    const m = small;
    const st = m;
    const tall = st;
    console.log(st);
    console.log(JSON.stringify(tall), Object.keys(st).join());
    tall.height = 8;
    console.log(small.height, m.height, st.height, tall, small);
    small.height = 9;
    console.log(m.height, st.height, tall.height);
}
three();
function asStyle(m) {
    return m;
}
const list = [
    {
        height: 1,
        name: "a"
    },
    {
        height: 2,
        name: "b"
    }
];
const styles = list.map((x)=>{
    const m = x;
    return asStyle(m);
});
for (const s of styles){
    s.height = (s.height ?? 0) * 10;
}
console.log(JSON.stringify(styles), JSON.stringify(list));
const other = {
    height: 3,
    deep: 2
};
const second = other;
const one = second;
const two = second;
const held = two;
console.log(one === two, held.deep, held);
const o = {
    a: 1,
    z: 2
};
const p = o;
const q = p;
q.b = "set";
console.log(q.b, p.b, p.a, o.a);
