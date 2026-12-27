const raw = JSON.parse('{"y":1,"s":"a long text for the heap"}');
const p = new Proxy(raw, {
    get(t, k) {
        return k === "all" ? JSON.stringify({ ...t }) : Reflect.get(t, k);
    },
});
console.log(p.all, p.y);
export {};
