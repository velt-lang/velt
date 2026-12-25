function log(what, v) {
    console.log(what);
    return v;
}
class C {
    get up() {
        console.log("get up");
        return (n)=>n + 2;
    }
}
let count = 0;
const g = {
    get m () {
        count++;
        console.log("get m");
        return (n)=>n * 10;
    }
};
console.log(g["m"](log("argument", 1)));
console.log(g["m"](count), g["m"](3));
const c = new C();
console.log(c["up"](log("argument", 1)), c["up"](4));
const o = {
    m: (n)=>"old " + n
};
const other = (n)=>"new " + n;
console.log(o["m"]((o.m = other, 1)), o["m"](2));
