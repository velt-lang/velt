// The Node twin of tests/golden/lang/object_view_refused_set.velt; its .out is what Node 22 prints.
function main() {
    const o = { h: { isServer: true, ctx: { url: "/" } }, pz: 1 };
    const u = o;
    const c = u;
    c.h = { ...c.h, isServer: false };
    console.log(o.h.isServer);
}
main();
