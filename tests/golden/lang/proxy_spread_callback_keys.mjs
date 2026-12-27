const px = new Proxy({ y: 7 }, {
    get(t, k) {
        return Reflect.get(t, k);
    },
});
const list = JSON.parse('[{"y":1,"s":"a long text for the heap"},{"y":2}]');
console.log(JSON.stringify(list.map((d) => ({ ...d, z: px.y }))));
export {};
