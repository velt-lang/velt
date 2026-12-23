class Big extends Error {
}
class Checked {
    v = 1;
    k(x) {
        if (x > 100) {
            throw new Big("big");
        }
        return x;
    }
}
function make(n) {
    return {
        get v () {
            return n;
        },
        k (x) {
            return x + n;
        }
    };
}
const a = new Checked();
const b = make(2);
const c = make(3);
function once(f) {
    return f(1);
}
console.log(a.k(1), b.k(2), c.k(3), once((x)=>b.k(x) + b.v));
try {
    console.log(a.k(101));
} catch (e) {
    console.log(e.message);
}
