// Node twin of proxy_spread_kept_keys.velt.
function copies() {
    const a = {
        y: 1,
        s: 5
    };
    const d = a;
    const e = {
        ...d,
        z: 1
    };
    console.log(e, Object.keys(e), JSON.stringify(e), "s" in e);
    console.log({
        k: 0,
        ...d
    }, {
        ...d,
        y: 3
    }, {
        ...{
            ...d
        },
        w: 2
    });
    const { y, ...rest } = d;
    console.log(y, rest);
    const px = new Proxy(d, {});
    console.log({
        ...px
    }, {
        ...px,
        q: 1
    }, px.y);
    const seen = [];
    const tr = new Proxy(d, {
        ownKeys: ()=>[
                "y"
            ],
        get: (t, k)=>{
            seen.push(String(k));
            return Reflect.get(t, k);
        }
    });
    console.log({
        ...tr
    }, seen);
    a.s = 6;
    console.log({
        ...d
    }, e, d);
    const plain = {
        y: 9
    };
    console.log({
        ...plain,
        z: 2
    }, [
        d,
        plain
    ].map((x)=>({
            ...x,
            i: 0
        })));
    const g = {
        ...d
    };
    console.log(g.s, Object.keys(g));
}
copies();
function state() {
    const src = {
        count: 1,
        list: [
            1,
            2
        ],
        extra: {
            deep: 1
        },
        note: "n"
    };
    const st = src;
    const handler = {
        set (t, k, v) {
            t[k] = v;
            return true;
        }
    };
    const p = new Proxy(st, handler);
    p.count = 5;
    const next = {
        ...st,
        count: st.count + 1
    };
    console.log(next, st, {
        ...p,
        count: 0
    });
    function reduce(s) {
        return {
            ...s,
            count: s.count * 2
        };
    }
    console.log(reduce(st), reduce(next), reduce(p));
}
state();
