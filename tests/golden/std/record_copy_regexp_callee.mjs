function escape(s) {
    return s.replace(/&/g, "&amp;").replace(/"/g, "&quot;");
}
function attributes(o) {
    return Object.entries(o).filter(([_, v])=>v !== undefined && v !== false).map(([k, v])=>v === true ? escape(k) : `${escape(k)}="${escape(String(v))}"`).join(" ");
}
function same(a, b) {
    return a === b;
}
let base;
for (const href of [
    "/x&y",
    "/" + 1
]){
    base = {
        href
    };
    console.log(attributes(base), same(base, base));
}
