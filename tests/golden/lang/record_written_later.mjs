// Node twin of record_written_later.velt.
const raw = JSON.parse('{"name":"a","tags":["x"]}');
const u = raw;
const set = (n)=>{
    raw.name = n;
};
set("c");
console.log(u.name);
function f(r) {
    const v = r;
    r.name = "z";
    return v.name;
}
console.log(f(raw), u.name);
