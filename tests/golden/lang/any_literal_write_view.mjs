// Node twin of any_literal_write_view.velt: prints its .out.

function literals() {
    const m = {
        mode: "on",
        level: 1,
        ok: true,
        extra: 0
    };
    const v = m;
    const held = v;
    held.mode = "off";
    m.level = 2;
    m.ok = false;
    console.log(v.mode, v.level, v.ok, m);
}
literals();
