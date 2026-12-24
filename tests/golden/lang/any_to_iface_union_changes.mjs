function tell(r) {
    return r.ok ? `good ${r.value} ${r.name()}` : `bad ${r.error} ${r.name()}`;
}
const plain = {
    ok: true,
    value: 1,
    error: "none",
    name: ()=>"plain"
};
const p = plain;
console.log(tell(p));
plain.ok = false;
plain.error = "broken";
console.log(tell(p), p.ok);
const state = {
    ok: false,
    value: 7
};
const live = {
    get ok () {
        return state.ok;
    },
    get value () {
        return state.value;
    },
    get error () {
        return "not yet";
    },
    name: ()=>"live"
};
const rs = [
    live,
    plain
];
console.log(rs.map(tell).join(", "));
state.ok = true;
state.value++;
console.log(rs.map(tell).join(", "));
const half = {
    ok: true,
    value: 3,
    name: ()=>"half"
};
const holder = {
    r: half
};
const h = holder;
console.log(tell(h.r));
half.value = 4;
console.log(tell(h.r), h.r.ok);
const loader = {
    id: 5,
    state: "pending",
    match: (arms)=>loader.state === "ready" ? arms.ready(loader.id) : arms.pending()
};
const l = loader;
const arms = {
    ready: (n)=>n * 2,
    pending: ()=>{
        throw new RangeError("too early");
    }
};
for (const s of [
    "pending",
    "ready"
]){
    loader.state = s;
    try {
        console.log(l.state, l.match(arms));
    } catch (e) {
        console.log(l.state, e.name, e.message);
    }
}
const base = loader;
loader.state = "pending";
try {
    console.log(base.match(arms));
} catch (e) {
    console.log("base", e.message);
}
