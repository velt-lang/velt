const o = {
    m: 1,
    n: 2
};
const row = o;
function read(r, more) {
    return r.m + (more ? more.m : 0);
}
const either = o;
console.log(row.m, read(o), read(o, o), typeof either === "string" ? either : either.m);
