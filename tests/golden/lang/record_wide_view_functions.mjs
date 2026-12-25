function add(r, k) {
    r[k] = (n)=>k + n;
}
function call(r, m) {
    m["c"] = (n)=>"c" + n;
    let s = "";
    for(const k in r){
        const f = r[k];
        if (f) s += f(2);
    }
    return s;
}
const table = {
    a: (n)=>"a" + n
};
const wide = table;
add(table, "b");
console.log(Object.keys(wide).join());
console.log(call(wide, table), call(table, table));
delete table["a"];
wide["d"] = (n)=>"wide" + n;
console.log("a" in wide, Object.keys(table).join(), call(table, table));
