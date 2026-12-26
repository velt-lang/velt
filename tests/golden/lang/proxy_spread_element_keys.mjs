const px = new Proxy({ q: 1 }, {});
console.log(px.q);
const list = [{ y: 1, s: "a long text for the heap" }, { y: 2 }];
for (const d of list) {
    const { y, ...rest } = d;
    console.log(y, JSON.stringify({ ...d }), JSON.stringify(rest));
}
console.log(JSON.stringify(list.map((d) => ({ ...d, y: 9 }))));
export {};
