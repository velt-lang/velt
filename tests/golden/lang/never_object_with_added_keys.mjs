const INERT = {
    state: "idle",
    value: null,
    match (arms) {
        return (arms.idle ?? arms.pending)?.();
    }
};
function use() {
    return INERT;
}
const first = {
    idle: ()=>"ma",
    ready: (v)=>v
};
console.log(first.ready("q"));
const s = use();
const l = {
    ready: (v)=>v,
    idle: ()=>"l",
    more: 1
};
const m = l;
console.log(Object.keys(m).join());
console.log(s.match({
    idle: ()=>"i",
    ready: (v)=>v
}));
console.log(use().match(m), s.match(first));
