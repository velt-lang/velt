// Node twin of any_tag_write_view.velt: prints its .out.

function member() {
    const x = {
        kind: "a",
        n: 4
    };
    x.kind = "a";
    const y = {
        kind: "b",
        s: "q"
    };
    const u = y;
    const w = u;
    y.s = "z";
    console.log(u.kind === "b" ? u.s : "", w.s);
    y.kind = "b";
    if (u.kind === "b") {
        u.s = "t";
    }
    console.log(y, w === y);
}
member();
