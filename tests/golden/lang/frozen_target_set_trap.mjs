const target = {
    x: 1
};
let traps = 0;
const trapped = new Proxy(target, {
    set (o, key, value) {
        traps++;
        return Reflect.set(o, key, value);
    }
});
const text = (e)=>e instanceof TypeError ? e.message : "no TypeError";
function change(p) {
    try {
        p.x += 1;
        console.log("written", p.x);
    } catch (e) {
        console.log(text(e));
    }
    try {
        p.name = "n" + p.x;
        console.log("added", p.name);
    } catch (e) {
        console.log(text(e));
    }
    try {
        delete p.name;
        console.log("deleted", p.name);
    } catch (e) {
        console.log(text(e));
    }
}
change(trapped);
Object.freeze(target);
change(trapped);
change(new Proxy(trapped, {}));
change(new Proxy(target, {}));
change(target);
console.log(target, traps);
const agrees = new Proxy(target, {
    set () {
        return true;
    }
});
function answered(o, key, value) {
    try {
        o[key] = value;
        console.log("answered", key, o[key]);
    } catch (e) {
        console.log(text(e));
    }
}
change(agrees);
answered(agrees, "x", 9);
answered(agrees, "x", 2);
answered(agrees, "other", 1);
answered(new Proxy(agrees, {}), "x", 9);
