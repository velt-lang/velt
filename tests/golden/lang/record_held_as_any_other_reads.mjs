// Node twin of record_held_as_any_other_reads.velt: prints its .out.

function load(s) {
    const v = JSON.parse(s);
    const c = v;
    if (c.n === undefined) c.n = 3;
    if (!v.quiet) console.log("loaded", v.name);
    return c;
}
function tested() {
    const v = JSON.parse('{"n":1,"list":[1],"debug":true}');
    const c = v;
    c.n = 5;
    if (v.debug) console.log(v["debug"], typeof v, v == null, v ? 1 : 2, "q" in v);
    const later = ()=>v.debug;
    console.log(c.n, later());
}
function spread() {
    const v = JSON.parse('{"m":1,"x":2}');
    const c = v;
    c.m = 4;
    const d = {
        ...c,
        k: "z"
    };
    console.log(d.m, v.x);
}
function inLoops() {
    const v = JSON.parse('{"t":1}');
    for(let i = 0; i < 3; i++){
        const y = v;
        y.t = i;
        console.log(y.t);
    }
    const w = JSON.parse('{"t":1}');
    for(let i = 0; i < 3; i++){
        const y = w;
        y.t += 1;
        console.log(y.t);
    }
}
function parts() {
    const v = JSON.parse('{"a":{"n":1,"list":[1]},"b":{"q":"s","o":[]},"rows":[{"n":1,"list":[]},{"n":2,"list":[]}]}');
    const c = v.a;
    c.n = 5;
    const d = v.b;
    console.log(c.n, d.q, v.b.q, v.rows.length);
    const r = v.rows[0];
    r.n = 7;
    console.log(r.n, v.rows[1].n);
    const t = JSON.parse('{"rows":[{"n":1,"list":[]},{"n":2,"list":[]}]}');
    for(let i = 0; i < t.rows.length; i++){
        const row = t.rows[i];
        row.n = 10 + i;
        console.log(row.n);
    }
    const w = JSON.parse('{"n":1,"list":[1],"q":"s","o":[]}');
    const e = w;
    e.n = 3;
    const f = w;
    console.log(e.n, f.q);
}
function record() {
    const r = {
        n: 1,
        list: [
            1
        ],
        quiet: true
    };
    const v = r;
    const c = v;
    c.n = 5;
    console.log(c.n, r["quiet"], r.quiet);
}
console.log(load('{"name":"x","list":[1]}').n);
tested();
spread();
inLoops();
parts();
record();
