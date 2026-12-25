class Err extends Error {
    c = 2;
}
function ov(f, g) {
    return String(f(g ?? 1));
}
const f0 = (d)=>{
    if (d <= 0) {
        return 0;
    }
    return Number(ov((x)=>x + "1", "2")) + f0(d - 1) + 0;
};
function f1(d) {
    if (d <= 0) {
        return 1;
    }
    return (()=>{
        const o = {
            a: 1,
            get b () {
                return this.a;
            },
            c (q) {
                return q + S4.f(d - 1);
            }
        };
        return o.c(o.b);
    })() + 1;
}
class M2 {
    f(d) {
        if (d <= 0) {
            return 2;
        }
        let i = 0;
        i = i + 1;
        return [
            d
        ].map((z)=>z + S4.f(d - 1))[0] + ({
            get v () {
                return S3.f(d - 1);
            },
            k: ()=>f1(d - 1)
        }).v;
    }
}
class S3 {
    static f(d) {
        if (d <= 0) {
            return 3;
        }
        if (d === 3) {
            throw new Err("t3");
        }
        return ({
            get v () {
                return f5(d - 1);
            },
            k: ()=>new M2().f(d - 1)
        }).v + 3;
    }
}
class S4 {
    static f(d) {
        if (d <= 0) {
            return 4;
        }
        if (d === 1) {
            throw new Err("t4");
        }
        return f0(d - 1) + 4;
    }
}
function f5(d) {
    if (d <= 0) {
        return 5;
    }
    return [
        d
    ].map((z)=>z + new M2().f(d - 1))[0] + ({
        get v () {
            return d;
        },
        k () {
            return f1(d - 1);
        }
    }).k();
}
function main() {
    for(let d = 0; d < 3; d++){
        try {
            console.log(0, d, f0(d));
        } catch (e) {
            console.log("E", e.message);
        }
    }
    for(let d = 0; d < 3; d++){
        try {
            console.log(1, d, f1(d));
        } catch (e) {
            console.log("E", e.message);
        }
    }
    for(let d = 0; d < 3; d++){
        try {
            console.log(2, d, new M2().f(d));
        } catch (e) {
            console.log("E", e.message);
        }
    }
    for(let d = 0; d < 3; d++){
        try {
            console.log(3, d, S3.f(d));
        } catch (e) {
            console.log("E", e.message);
        }
    }
    for(let d = 0; d < 3; d++){
        try {
            console.log(4, d, S4.f(d));
        } catch (e) {
            console.log("E", e.message);
        }
    }
    for(let d = 0; d < 3; d++){
        try {
            console.log(5, d, f5(d));
        } catch (e) {
            console.log("E", e.message);
        }
    }
}
main();
