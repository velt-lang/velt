// Node twin of extra_keys_values.velt.
function converted() {
    function conv(a) {
        return a;
    }
    {
        const a = {
            y: 1,
            s: 5
        };
        const d = conv(a);
        console.log(Object.entries(d), Object.values(d), Object.keys(d));
        for (const [k, v] of Object.entries(d)){
            console.log(k, v + 1);
        }
        for (const v of Object.values(d)){
            console.log(v * 2);
        }
        let t = 0;
        for (const v of Object.values(d)){
            t += v;
        }
        console.log(t);
        console.log(Object.fromEntries(Object.entries(d)), new Map(Object.entries(d)));
        const plain = {
            y: 4
        };
        console.log(Object.entries(plain), Object.values(plain));
        console.log(Object.entries(conv({
            y: 2
        })), Object.entries(d).map(([k, v])=>k + v).join());
        console.log(Object.values(conv(a)).length, Object.entries({
            ...d,
            z: 1
        }));
    }
}
converted();
function record() {
    const r = {
        q: "a",
        page: 2,
        extra: "e"
    };
    const p = r;
    p.page = 3;
    console.log(Object.entries(p), Object.values(p));
    delete p.page;
    console.log(Object.entries(p), Object.values(p));
}
record();
function changed() {
    const a = {
        y: 1,
        s: 5,
        deep: {
            q: [
                1,
                2
            ]
        }
    };
    const h = {
        d: a,
        l: [
            a
        ]
    };
    const w = a;
    w.y = 7;
    console.log(Object.entries(w).length, Object.values(w));
    delete w.s;
    console.log(Object.entries(w));
}
changed();
function spread() {
    const a = {
        y: 1,
        s: 5
    };
    const d = a;
    const e = {
        ...d,
        z: 1
    };
    console.log(e, Object.keys(e), JSON.stringify(e));
    console.log(Object.entries(e));
    console.log(Object.keys({
        ...d,
        z: 1
    }));
    console.log(Object.entries({
        ...d,
        z: 1
    }));
}
spread();
function literals() {
    const r = {
        a: 1
    };
    console.log(Object.entries({
        ...r,
        b: 2
    }), Object.values({
        ...r
    }));
    const o = {
        x: 1,
        y: 2
    };
    console.log(Object.entries({
        ...o,
        z: 3
    }), Object.values({
        ...o,
        x: 5
    }));
    const q = {};
    console.log(Object.entries({
        ...q,
        k: 1
    }));
    for (const [k, v] of Object.entries({
        ...o
    })){
        console.log(k, v);
    }
    const an = {
        p: 1
    };
    console.log(Object.values({
        ...an,
        c: 1
    }), Object.entries({
        a: 1
    }));
}
literals();
