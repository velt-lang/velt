const INERT = (()=>{
    const cell = {
        state: "idle",
        value: null,
        match (arms) {
            arms.hits += 1;
            return arms.idle?.();
        },
        each (f) {
            return 0;
        }
    };
    return Object.freeze(cell);
})();
function start(v) {
    if (v === null) {
        const held = INERT;
        return held;
    }
    return {
        state: "ready",
        value: v,
        match (arms) {
            return arms.ready(v);
        },
        each (f) {
            f(v);
            return 1;
        }
    };
}
for (const s of [
    start(null),
    start("abc")
]){
    const arms = {
        idle: ()=>"none",
        ready: (v)=>v.toUpperCase(),
        hits: 0
    };
    console.log(s.state, String(s.value), s.match(arms), arms.hits);
    console.log(s.each((v)=>console.log("each", v)), s.match({
        ready: (v)=>v.length,
        hits: 0
    }));
}
const n = start(null);
console.log(n.match({
    idle: ()=>[
            1,
            2
        ],
    ready: (v)=>[
            v
        ],
    hits: 0
}), n.state === "idle");
console.log(JSON.stringify(n));
class Box {
    v;
    n = 0;
    constructor(v){
        this.v = v;
    }
    put(f) {
        this.n++;
        if (this.v !== undefined) {
            f(this.v);
        }
        return this.n;
    }
}
const empty = new Box();
const words = empty;
const counts = empty;
console.log(words.put((v)=>console.log(v)), counts.put((v)=>console.log(v + 1)), words.n);
words.n = 9;
console.log(counts.n, words === empty);
const NONE = {
    kind: "none",
    get (k) {
        console.log("get", k);
        return undefined;
    },
    each (f) {}
};
const table = NONE;
console.log(table.kind, table.get("a"), NONE.get("b"));
table.each((k, v)=>console.log(k, v));
const whole = NONE;
console.log(whole.kind, whole.get("c"));
const lit = {
    on: true,
    value: 4,
    show (f) {
        return f(4);
    }
};
const dark = {
    on: false,
    show (f) {
        return "off";
    }
};
for (const x of [
    lit,
    dark
]){
    const loose = x;
    console.log(loose.on, loose.show((v)=>"v" + v), loose.on ? loose.value : "-");
}
const still = INERT;
console.log(still.state, still.each((v)=>console.log(v)));
let kept = null;
const KEEPER = {
    keep (arms) {
        arms.hits += 10;
        kept = arms;
        return arms.idle ? arms.idle() : "nothing";
    },
    has (arms) {
        return kept === arms;
    }
};
const keeper = KEEPER;
const first = {
    idle: ()=>"first",
    ready: (v)=>v.toUpperCase(),
    hits: 1
};
console.log(keeper.keep(first), first.hits, keeper.has(first), keeper.has({
    ...first
}));
console.log(first.ready("still"));
