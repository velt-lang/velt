const o = {
    a: 1,
    b: 2
};
function get(s) {
    const k = s;
    return o[k];
}
console.log(get("a"), get("b"), get("zz"));
function label(s) {
    const k = s;
    const v = o[k];
    if (v === undefined) {
        return `unknown ${k}`;
    }
    return `${k}=${v}`;
}
console.log(label("a"), label("zz"));
function has(s) {
    const k = s;
    if (!(k in o)) {
        return "no";
    }
    return "yes " + o[k];
}
console.log(has("b"), has("zz"));
function pick(s) {
    const k = s;
    switch(k){
        case "a":
            return "A" + o[k];
        case "b":
            return "B" + o[k];
        default:
            return "?";
    }
}
console.log(pick("a"), pick("b"), pick("zz"));
const late = (s)=>{
    const k = s;
    return ()=>o[k] ?? 0;
};
console.log(late("a")(), late("zz")());
function dynamic(s) {
    const k = s;
    return o[k] ?? 0;
}
console.log(dynamic("b"), dynamic(7), dynamic(null));
const names = {
    a: "A",
    b: "B"
};
const more = {
    a: 10
};
function all(s) {
    const k = s;
    return `${o[k]} ${names[k]} ${more[k]}`;
}
console.log(all("a"), all("b"), all("zz"));
function set(s, n) {
    const k = s;
    if (o[k] === undefined) {
        return;
    }
    o[k] = n;
    o[k]++;
    o[k] += 10;
}
set("a", 5);
set("zz", 6);
console.log(o);
const show = (k)=>"key " + k;
function both(s) {
    const k = s;
    return show(k) + " " + o[k];
}
console.log(both("b"));
