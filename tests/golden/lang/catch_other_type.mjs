// Node twin of catch_other_type.velt: prints its .out.

function parse(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return {
            ok: false,
            error: e.name
        };
    }
    return {
        ok: true,
        value: 1
    };
}
for (const x of [
    null,
    {
        y: {
            z: 0
        }
    }
]){
    const r = parse(x);
    console.log(r.ok ? r.value : r.error);
}
function pair(x) {
    try {
        return {
            error: null,
            data: x.y.z
        };
    } catch (e) {
        return {
            error: e.message,
            data: null
        };
    }
}
console.log(pair(null), pair({
    y: {
        z: 3
    }
}));
function more(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return {
            ok: false,
            why: String(e)
        };
    }
    return {
        ok: true
    };
}
console.log(more(null), more({
    y: {
        z: 0
    }
}));
function text(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return e.name;
    }
    return [
        1,
        2
    ];
}
const t = text(null);
console.log(typeof t === "string" ? t.length : t[0]);
function map(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return new Map([
            [
                "error",
                e.name
            ]
        ]);
    }
    return "fine";
}
console.log(map(null), map({
    y: {
        z: 0
    }
}));
function tuple(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return [
            e.name,
            2
        ];
    }
    return new Set([
        1
    ]);
}
console.log(tuple(null), tuple({
    y: {
        z: 0
    }
}));
function only(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return e.name;
    }
}
console.log(only(null), only({
    y: {
        z: 0
    }
}) ?? "nothing");
function nested(x, depth) {
    if (depth > 0) {
        nested(x, depth - 1);
    }
    try {
        x.y.z = 1;
    } catch (e) {
        if (depth === 1) {
            return {
                list: [
                    e.name
                ]
            };
        }
        return {
            depth,
            last: e instanceof TypeError ? e.name : "?"
        };
    }
    return null;
}
console.log(nested(null, 1), nested(null, 2), nested({
    y: {
        z: 0
    }
}, 0));
const frozen = Object.freeze({
    n: 1
});
const write = ()=>{
    try {
        frozen.n = 2;
    } catch (e) {
        return {
            failed: e.name
        };
    } finally{
        console.log("tried");
    }
    return frozen.n;
};
console.log(write());
class Box {
    inner;
    constructor(inner){
        this.inner = inner;
    }
    open() {
        try {
            return this.inner.a.b;
        } catch (e) {
            return {
                empty: e.name
            };
        }
    }
    get size() {
        try {
            return this.inner.a.length;
        } catch (e) {
            return e.name;
        }
    }
}
console.log(new Box(null).open(), new Box({
    a: {
        b: 5
    }
}).open(), new Box(null).size);
async function later(x) {
    try {
        await x.y.z();
    } catch (e) {
        return {
            ok: false,
            error: e.name
        };
    }
    return "done";
}
console.log(await later(null), await later({
    y: {
        z: async ()=>1
    }
}));
console.log([
    null,
    {
        y: {
            z: 0
        }
    }
].map((x)=>{
    try {
        x.y.z = 1;
    } catch (e) {
        return {
            bad: e.name
        };
    }
    return x.y.z;
}));
function load(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return e;
    }
    return {
        data: 1,
        error: null
    };
}
const loaded = load({
    y: {
        z: 0
    }
});
if (typeof loaded === "object" && loaded !== null) {
    console.log(Object.keys(loaded).join(), "error" in loaded);
}
function act(x) {
    try {
        x.y.z = 1;
    } catch (e) {
        return e.name;
    }
    return ()=>5;
}
const acted = act({
    y: {
        z: 0
    }
});
if (typeof acted === "object") {
    console.log("an object");
} else if (typeof acted === "function") {
    console.log(acted());
}
