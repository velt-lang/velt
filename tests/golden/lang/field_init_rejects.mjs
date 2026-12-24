class Negative extends Error {
}
async function load(x) {
    if (x < 0) {
        throw new Negative("negative " + x);
    }
    return x;
}
class Source {
    p = load(1);
    check = (x)=>{
        if (x < 0) {
            throw new Negative("checked " + x);
        }
        return x;
    };
}
class Broken extends Source {
    p = load(-2);
}
class Strict extends Source {
    check = (x)=>{
        if (x < 5) {
            throw new RangeError("small " + x);
        }
        return x;
    };
}
for (const s of [
    new Source(),
    new Broken(),
    new Strict()
]){
    try {
        console.log("p", await s.p);
    } catch (e) {
        console.log("rejected", e.message);
    }
    try {
        console.log("check", s.check(2), s.check(-1));
    } catch (e) {
        console.log("threw", e.message);
    }
}
class Many {
    all = [
        load(3),
        load(-4)
    ];
}
for (const p of new Many().all){
    try {
        console.log("one", await p);
    } catch (e) {
        console.log("rejected", e.message);
    }
}
