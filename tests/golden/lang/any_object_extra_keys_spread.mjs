const src = ()=>({
        x: "a",
        d: 1,
        y: [
            1,
            2
        ]
    });
function spreads() {
    const t = src();
    const own = {
        q: "s",
        d: 2
    };
    const s = {
        ...t,
        q: "z"
    };
    console.log(s, Object.keys(s), "x" in s, JSON.stringify(s));
    console.log({
        first: 0,
        ...t
    }, {
        ...t,
        ...own
    }, {
        ...own,
        ...t
    }, {
        ...own
    });
    const again = {
        ...{
            ...t
        },
        d: 5
    };
    console.log(again, [
        t,
        own
    ].map((v, i)=>({
            ...v,
            i
        })));
    const over = {
        ...t,
        x: 7,
        y: true
    };
    console.log(over, over.x + 1, over.y);
}
function rests() {
    const t = src();
    const { d, ...rest } = t;
    console.log(d, rest, Object.keys(rest));
}
function missing() {
    const t = src();
    const none = undefined;
    console.log({
        k: 1,
        ...t
    }, {
        k: 1,
        ...none
    });
    console.log([
        true,
        false
    ].map((b)=>({
            z: 1,
            ...b ? t : {}
        })));
}
const given = ()=>({
        retries: 2,
        timeout: 50,
        names: [
            "a",
            "b"
        ],
        more: 1
    });
function defaults() {
    const opts = given();
    const base = {
        retries: 1,
        timeout: 10,
        names: [
            "z"
        ]
    };
    const m = {
        ...base,
        ...opts
    };
    m.names.push("c");
    console.log(m, m.timeout + 1, m.names.length, Object.keys(m));
    console.log(base, {
        ...opts,
        ...base
    }, {
        ...base,
        ...opts,
        timeout: 7
    });
    const own = {
        retries: 3
    };
    for (const o of [
        opts,
        own
    ]){
        const { timeout, names } = {
            ...base,
            ...o
        };
        console.log(timeout, names);
    }
}
const some = ()=>({
        retries: 2,
        name: "n",
        names: [
            "a"
        ],
        more: 1
    });
function optional() {
    const opts = some();
    const base = {
        retries: 1,
        name: "d",
        names: [
            "z"
        ]
    };
    const m = {
        ...base,
        ...opts
    };
    m.names.push("c");
    console.log(m, m.name + "!", base, Object.keys(m));
    const last = {
        name: "last"
    };
    console.log({
        ...base,
        ...opts,
        ...last
    }, {
        ...opts,
        ...base
    }, {
        ...last,
        ...opts,
        name: "k"
    });
    let cur = {};
    for (const o of [
        opts,
        {
            retries: 7
        },
        opts
    ]){
        cur = {
            ...cur,
            ...o,
            ...{
                retries: 9
            }
        };
        console.log(cur, "name" in cur);
    }
}
function apart() {
    const t = src();
    const s = {
        ...t
    };
    const a = s;
    a.x = "changed";
    a.added = 1;
    delete a.y;
    console.log(s, t);
    const b = t;
    b.x = "later";
    console.log(s, {
        ...t
    });
}
const next = (v)=>{
    const n = {
        ...v,
        d: (v.d ?? 0) + 1
    };
    return n;
};
async function later(v) {
    await null;
    const n = {
        ...v,
        q: "async"
    };
    await null;
    return n;
}
class Holder {
    #t;
    constructor(t){
        this.#t = {
            ...t
        };
    }
    with(d) {
        return {
            ...this.#t,
            d
        };
    }
}
spreads();
rests();
missing();
defaults();
optional();
apart();
let cur = src();
for(let i = 0; i < 3; i++){
    cur = next(cur);
}
console.log(cur, next({
    q: "own"
}));
console.log(await later(src()), new Holder(src()).with(9));
