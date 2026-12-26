let calls = 0;
let failAt = 0;
function text(name) {
    calls += 1;
    if (calls === failAt) {
        throw new RangeError("at " + name);
    }
    return name + "!";
}
function literal() {
    return {
        a: text("a"),
        b: text("b"),
        c: [
            text("c").length
        ],
        d: text("d"),
        e: {
            x: text("e")
        }
    };
}
function caught() {
    const before = text("before");
    try {
        const s = {
            a: text("a"),
            b: text("b"),
            ...literal(),
            d: text("d2")
        };
        const more = [
            text("m0"),
            text("m1"),
            s.a ?? "none"
        ];
        return more.join() + Object.keys(s).join("");
    } catch (e) {
        return before + " caught " + e.message;
    } finally{
        calls += 0;
    }
}
function moves() {
    const out = [];
    const first = {
        a: text("first"),
        c: [
            1
        ]
    };
    const second = {
        a: text("second"),
        c: [
            2
        ]
    };
    text("before");
    out.push(first);
    text("between");
    out.push(second);
    return out.length + text("after").length;
}
function branches(flag) {
    let kept = text("kept");
    let moved = [
        text("moved")
    ];
    let into = [];
    if (flag) {
        into.push(moved);
    }
    for(let i = 0; i < 2; i++){
        const inner = text("inner" + i);
        if (i === 1) {
            kept = text(inner);
        }
        try {
            into.push([
                text("deep"),
                text("deeper")
            ]);
        } catch (e) {
            into.push([
                e.message
            ]);
            kept += text("handler");
        }
    }
    return kept + into.map((x)=>x.join("+")).join("/");
}
async function later(n) {
    const a = text("a");
    await Promise.resolve(n);
    const s = {
        a,
        b: text("b"),
        c: [
            n
        ],
        d: text("d")
    };
    await Promise.resolve(n);
    return ({
        ...s,
        e: {
            x: text("e")
        }
    }).e.x + s.a;
}
function* steps() {
    const a = text("a");
    yield a;
    const s = [
        text("b"),
        text("c")
    ];
    yield s.join();
    yield text("d");
}
function attempt(name, f) {
    for(failAt = 0, calls = 0;; failAt++){
        calls = 0;
        let shown;
        try {
            shown = f();
        } catch (e) {
            shown = "threw " + e.message;
        }
        console.log(name, failAt, shown);
        if (failAt > calls) {
            return;
        }
    }
}
attempt("literal", ()=>JSON.stringify(literal()));
attempt("caught", caught);
attempt("moves", ()=>String(moves()));
attempt("branches", ()=>branches(true));
attempt("branches", ()=>branches(false));
attempt("steps", ()=>[
        ...steps()
    ].join());
for(failAt = 0; failAt < 6; failAt++){
    calls = 0;
    try {
        console.log("later", failAt, await later(failAt));
    } catch (e) {
        console.log("later", failAt, "threw", e.message);
    }
}
const base = {
    p: "p",
    q: {
        x: "q"
    },
    r: "r",
    s: [
        "s"
    ],
    t: "t"
};
const over = {
    t: "T",
    s: [
        "S"
    ],
    r: 7,
    q: {
        x: "Q"
    }
};
let bad = "";
function watched(o, name) {
    return new Proxy(o, {
        get (t, k, r) {
            if (name + String(k) === bad) {
                throw new TypeError("no " + bad);
            }
            return Reflect.get(t, k, r);
        }
    });
}
function merge(a, b) {
    return {
        ...a,
        p: "mine",
        ...b
    };
}
const wa = watched(base, "a.");
const wb = watched(over, "b.");
for (const at of [
    "",
    "a.p",
    "a.q",
    "a.s",
    "a.t",
    "b.t",
    "b.s",
    "b.r",
    "b.q",
    "b.p"
]){
    bad = at;
    try {
        const m = merge(wa, wb);
        m.q.x += "+";
        console.log(at, Object.keys(m).join(), m.p, m.q?.x, m.r, m.s?.join(), m.t);
    } catch (e) {
        console.log(at, e.name, e.message);
    }
}
bad = "";
console.log(JSON.stringify(base), JSON.stringify(over));
