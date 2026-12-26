// Node twin of extra_keys_values_proxy.velt.
async function proxied() {
    const a = {
        y: 1,
        s: 5
    };
    const d = a;
    const px = new Proxy(d, {});
    console.log(Object.entries(px), Object.values(px), Object.entries(d));
    async function f() {
        await null;
        return Object.entries(d);
    }
    console.log(await f());
}
await proxied();
