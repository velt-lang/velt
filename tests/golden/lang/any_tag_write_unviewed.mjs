// Node twin of any_tag_write_unviewed.velt: prints its .out.

function look(o) {
    const u = o;
    const w = u;
    w.kind = u.kind;
    return u.kind === "a" ? `a${u.n}` : `b${u.s}`;
}
function unviewed() {
    const x = {
        kind: "z",
        n: 4,
        more: 1
    };
    x.kind = "y";
    x.kind = "a";
    console.log(look(x));
    x.n = 5;
    console.log(look(x));
    x.kind = "other";
    console.log(x.kind);
}
unviewed();
