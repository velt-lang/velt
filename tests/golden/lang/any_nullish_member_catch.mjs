class Big {
    s = "x".repeat(20);
}
function set(x, i) {
    try {
        if (i === 0) {
            x.a = "v".repeat(10);
        }
        if (i === 1) {
            x[2] = new Big();
        }
        if (i === 2) {
            return String(x[1.5]);
        }
        if (i === 3) {
            x.f(new Big());
        }
        if (i === 4) {
            return String(x["k" + i]);
        }
        if (i === 5) {
            x.n += 1;
        }
        if (i === 7) {
            return String(x.a.b.c);
        }
        if (i === 8) {
            const { p } = x;
            return String(p);
        }
        return "ok";
    } catch (e) {
        return (e instanceof TypeError) + " " + e.message;
    }
}
for(let i = 0; i < 8; i++){
    console.log(i, set(null, i));
    console.log(i, set(undefined, i));
}
console.log(set({
    a: {
        b: undefined
    }
}, 7));
async function later(x) {
    await null;
    try {
        return x.v;
    } catch  {
        return -1;
    } finally{
        console.log("finally");
    }
}
function nested(x) {
    let out = "";
    for (const k of [
        "a",
        "b"
    ]){
        try {
            const held = [
                k + "1",
                k + "2"
            ].map((s)=>s + "!");
            try {
                out += x[k].z;
            } finally{
                out += held.join();
            }
        } catch (e) {
            out += "|" + e.message + "|";
        }
    }
    return out;
}
console.log(nested({
    a: {
        z: 1
    },
    b: null
}));
later(null).then((v)=>console.log(v));
later({
    v: 2
}).then((v)=>console.log(v));
