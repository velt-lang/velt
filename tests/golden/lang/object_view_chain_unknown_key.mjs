const made = new Proxy({
    a: 1
}, {});
console.log(made.a);
function key(...parts) {
    return parts.join("");
}
function computed() {
    const src = {
        height: 5,
        deep: 1
    };
    const m = src;
    const s = m;
    s[key("hei", "ght")] = 8;
    console.log(src.height, m.height, s, JSON.stringify(s));
}
computed();
function reflect() {
    const src = {
        height: 5,
        deep: 1
    };
    const m = src;
    const s = m;
    console.log(Reflect.set(s, "height", 9), src.height, Object.keys(s).join());
    console.log(Reflect.deleteProperty(s, "width"), s);
}
reflect();
function sameFields() {
    const src = {
        size: 5
    };
    const p = src;
    const q = p;
    q[key("si", "ze")] = 6;
    console.log(src.size, p.size, q.size);
    Reflect.set(q, "size", 7);
    console.log(src.size, p.size, q.size);
}
sameFields();
function fresh() {
    const o = {
        r: 1
    };
    return o;
}
function patched() {
    const s = fresh();
    const patch = {
        g: 4,
        r: 2
    };
    for (const k of Object.keys(patch)){
        s[k] = patch[k];
    }
    console.log(s.r, s.g);
}
patched();
