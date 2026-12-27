// The Node twin of tests/golden/lang/frozen_iface_bound_written.velt.
function flip(t) {
    try {
        t.aborted = true;
        return "w";
    } catch  {
        return "TE";
    }
}
function flipAll(ts) {
    let r = "";
    for(let i = 0; i < ts.length; i++){
        try {
            ts[i].aborted = true;
            r += "w";
        } catch  {
            r += "T";
        }
    }
    return r;
}
const s = Object.freeze({
    aborted: false,
    check: ()=>"ok"
});
const u = {
    aborted: false,
    check: ()=>"no"
};
console.log(flip(s), s.aborted, flip(u), u.aborted, flipAll([
    s,
    u
]), s.aborted);
const m = Object.freeze({
    aborted: false,
    extra: 1,
    check: ()=>"ok"
});
const seen = m;
console.log(flip(m), m.aborted, flip(seen), seen.aborted, m.extra);
