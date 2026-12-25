function make(name) {
    return name;
}
function make2(name) {
    return name;
}
function f(x) {
    return x * 2;
}
const obj = {
    a: 1,
    g: f,
    s: "x"
};
const xs = [
    1,
    2
];
class C {
    m() {
        return make("this");
    }
}
console.log(make("f"), make("member"), make("array"), make("union"));
console.log(make2("two"), make2("second"), make("new"), new C().m());
console.log(make("template"), make("conditional"));
const o = {
    make
};
console.log(o.make("method"), o?.make("optional"));
const n = 3;
const y = 1;
console.log("a" < typeof n, typeof n > typeof f, n < y ? typeof n : typeof f);
for(let i = 0; "a" < typeof i && i < 2; i++){
    console.log(i, typeof i < typeof f);
}
