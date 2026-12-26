function main() {
    const o = { h: { isServer: true, ctx: { url: "/" } }, pz: 1 };
    const u = o;
    const c = u;
    c.h = { ...c.h, isServer: false };
    console.log(o.h.isServer);
}
main();
