const table = {
    check (x) {
        if (x < 0) {
            throw new RangeError("neg");
        }
        if (x > 5) {
            throw new TypeError("big");
        }
        return x;
    }
};
const via = (x)=>table.check(x);
const both = (x)=>table.check(x);
const o = {
    go (x) {
        return table.check(x);
    }
};
class Held {
    f = (x)=>table.check(x);
}
function failure(f) {
    try {
        f();
    } catch (e) {
        return "caught " + e.message;
    }
    return "none";
}
const held = new Held();
for (const x of [
    1,
    -1,
    7
]){
    try {
        console.log(via(x));
    } catch (e) {
        console.log("arrow", e.message);
    }
    try {
        console.log(both(x));
    } catch (e) {
        console.log("union", e.message);
    }
    try {
        console.log(o.go(x));
    } catch (e) {
        console.log("method", e.message);
    }
    try {
        console.log(held.f(x));
    } catch (e) {
        console.log("field", e.message);
    }
    console.log(failure(()=>{
        table.check(x);
    }));
}
