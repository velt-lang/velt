// Node twin of union_condition_frees.velt.
class Named {
    name;
    constructor(name){
        this.name = name;
    }
}
class Counted {
    n;
    constructor(n){
        this.n = n;
    }
}
const long = "a text that is long enough for the heap ";
let made = 0;
function shape(n) {
    made++;
    return n % 2 === 0 ? {
        k: "a",
        s: long + n
    } : {
        k: "b",
        n
    };
}
function text(n) {
    made++;
    return n > 2 ? long + n : n - 1;
}
function mixed(n) {
    made++;
    if (n === 0) {
        return "";
    }
    if (n === 1) {
        return false;
    }
    return n % 2 === 0 ? {
        a: long + n
    } : long + n;
}
function either(n) {
    made++;
    return n % 2 === 0 ? new Named(long + n) : new Counted(n);
}
function conditions(n) {
    let t = "";
    if (shape(n)) {
        t += "a";
    }
    if (!text(n)) {
        t += "b";
    }
    if (mixed(n) && either(n)) {
        t += "c";
    }
    if (n > 9 || mixed(n)) {
        t += "d";
    }
    t += text(n) ? "e" : "f";
    if (Boolean(mixed(n))) {
        t += "g";
    }
    if (shape(n) ?? shape(n + 1)) {
        t += "h";
    }
    const b = !!mixed(n);
    return t + b;
}
function loops(n) {
    let i = 0;
    while(shape(n) && i < 2){
        i++;
    }
    do {
        i++;
    }while (text(n) && i < 5)
    for(; mixed(n) && i < 7; i++){
        ;
    }
    for (const x of [
        1,
        2
    ]){
        if (either(x)) {
            continue;
        }
        i += 100;
    }
    return i;
}
function leaves(n) {
    try {
        if (shape(n)) {
            throw new Error("thrown " + n);
        }
    } catch (e) {
        if (mixed(n)) {
            return e.message;
        }
    }
    return "end";
}
function kept(n) {
    const u = mixed(n);
    if (!u) {
        return "falsy";
    }
    return typeof u === "string" ? u.slice(-1) : typeof u;
}
for(let n = 0; n < 5; n++){
    console.log(n, conditions(n), loops(n), leaves(n), kept(n));
}
console.log(made);
