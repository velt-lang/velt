const px = new Proxy({
    a: 1
}, {});
console.log(px.a);
const rows = [
    {
        height: 1,
        deep: 1
    },
    {
        height: 2,
        deep: 2
    }
];
const ms = rows;
console.log(ms[1].height);
const m = {
    height: 4
};
const st = m;
st.height = 3;
console.log(st.height, m.height);
function area(s) {
    if (s.scale === undefined) {
        s.scale = 2;
    }
    return s.scale * (s.side ?? 0);
}
const small = {
    side: 5,
    deep: 1
};
const box = small;
console.log(area(box));
const list = [
    {
        scale: 1,
        side: 2
    }
];
console.log(JSON.stringify(list));
