const INERT = (()=>{
    const cell = {
        state: "idle",
        value: null,
        hasValue: false,
        error: null,
        loading: false,
        match (arms) {
            return (arms.idle ?? arms.pending)?.();
        }
    };
    return Object.freeze(cell);
})();
function ready(v) {
    return {
        state: "ready",
        value: v,
        hasValue: true,
        error: null,
        loading: false,
        match (arms) {
            return arms.ready?.(v);
        }
    };
}
function failed(v, e) {
    return {
        state: "error",
        value: v,
        hasValue: true,
        error: e,
        loading: false,
        match (arms) {
            return arms.error?.(e, {
                retry: ()=>{},
                value: v,
                hasValue: true
            });
        }
    };
}
function cast() {
    return INERT;
}
function itself() {
    return INERT;
}
function unknown() {
    return INERT;
}
function dynamic() {
    const held = INERT;
    return held;
}
const states = [
    cast(),
    itself(),
    unknown(),
    dynamic(),
    ready("abc"),
    failed("old", new Error("bad"))
];
for (const s of states){
    const text = s.match({
        idle: ()=>"none",
        ready: (v)=>v.toUpperCase(),
        error: (e, c)=>e.message + (c.hasValue ? c.value : "-")
    });
    const size = s.match({
        ready: (v)=>v.length,
        error: (e, c)=>c.hasValue ? c.value.length : 0
    });
    console.log(s.state, s.value, s.loading, text, size);
}
console.log(cast().match({
    pending: ()=>5,
    ready: (v)=>v + 1
}), INERT.match({
    idle: ()=>"own"
}));
