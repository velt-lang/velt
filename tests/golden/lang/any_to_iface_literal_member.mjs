const a = {
    k: "a",
    go: ()=>1
};
const d = a;
console.log(d.k, d.go());
const every = {
    k: "a",
    n: 2,
    minus: -3,
    yes: true,
    m: "y",
    go: ()=>2
};
const e = every;
console.log(e.k, e.n, e.minus, e.yes, e.m, e.maybe, e.go());
console.log(e.n === 2, e.m === "y", e.m === "x");
function viaAny(s) {
    const x = s;
    return x;
}
for (const s of [
    viaAny({
        k: "a",
        n: 1,
        go: ()=>3
    }),
    viaAny({
        k: "b",
        n: 2,
        go: ()=>4
    })
]){
    console.log(s.k, s.n, s.go());
}
const turns = {
    turn: (x, by)=>x === "on" && by === 2 ? "left" : "right"
};
const t = turns;
console.log(t.turn("on", 2), t.turn("off", 2), t.turn("on", 1));
function show(x) {
    const s = x;
    switch(s.kind){
        case "circle":
            return `circle ${s.r} ${s.area()}`;
        case "square":
            return `square ${s.side} ${s.area()}`;
    }
}
console.log(show({
    kind: "circle",
    r: 2,
    area: ()=>12
}));
console.log(show({
    kind: "square",
    side: 3,
    area: ()=>9
}));
