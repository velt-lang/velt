// Node twin of tests/golden/lang/as_const_tags_last.velt.
const part1 = ()=>{
    const s = {
        t: "a"
    };
    const w = s;
    const m = {
        ok: "y",
        v: 1
    };
    if (m.ok === "y") {
        console.log("yes");
    }
    const n = m;
    console.log(n.v, w.t);
};
part1();
const part2 = ()=>{
    const s = {
        t: "a"
    };
    const w = s;
    const m = {
        ok: true,
        v: 1
    };
    if (m.ok) {
        console.log("yes");
    }
    const n = m;
    n.ok = false;
    console.log(n.v, n.ok, w.t);
};
part2();
const part3 = ()=>{
    const ds = [
        "a",
        "b"
    ];
    const w = ds;
    const m = {
        n: 3,
        v: 1
    };
    if (m.n === 3) {
        console.log("three");
    }
    const o = m;
    console.log(o.n + 1, w);
};
part3();
const part4 = ()=>{
    const w = {
        t: "a"
    };
    const s = {
        t: "a"
    };
    const w2 = s;
    function f(k) {
        return {
            ok: "y",
            v: k ? 1 : 2
        };
    }
    const m = f(true);
    switch(m.ok){
        case "y":
            console.log("yes");
    }
    const all = [
        m,
        {
            ok: "z",
            v: 3
        }
    ];
    console.log(all.length, w.t, w2.t);
};
part4();
const part5 = ()=>{
    const mixed = [
        "a",
        {
            id: 7
        }
    ];
    const id = mixed[1].id;
    function r(k) {
        if (k) {
            return {
                ok: "y",
                v: 1
            };
        }
        return {
            ok: "n",
            e: "no"
        };
    }
    const x = r(true);
    console.log(id, mixed[0].toUpperCase(), x.ok === "y" ? x.v : x.e);
};
part5();
const part6 = ()=>{
    const seen = [];
    const watched = new Proxy({
        n: 1
    }, {
        get (t, k, r) {
            seen.push(String(k));
            return Reflect.get(t, k, r);
        }
    });
    const loose = watched;
    const twice = (f, n)=>f(f(n));
    function r(k) {
        if (k) {
            return {
                ok: "y",
                v: 1
            };
        }
        return {
            ok: "n",
            e: "no"
        };
    }
    const x = r(true);
    console.log(x.ok === "y" ? x.v : x.e, loose.n, watched.n, seen.length, twice((n)=>n + 1, 2));
};
part6();
