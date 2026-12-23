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
console.log(m, small.height);
small.height = 6;
console.log(st.height, m.height, JSON.stringify(m), Object.keys(m).join());
set(st, 7);
console.log(small, m.height, JSON.stringify(st), Object.keys(st).join());
const ms = [
    small
];
const first = ms[0];
set(first, 8);
console.log(first, small.height, made.a);
