// check: no leaks
// A second name for an object of numbers is the same object, whatever gives it: an assignment
// used as a value, `?.`, a promise awaited again. Each case has a type of its own, as whether a
// type's objects are shared is decided for the whole program (#5662).

async function assignExpr() {
    let a;
    let b;
    a = b = {
        n1: 1
    };
    a.n1 = 7;
    console.log("assignExpr", b.n1, a === b);
}
async function logand() {
    const h = {
        o: {
            n2: 1
        }
    };
    const a = h?.o ?? {
        n2: 0
    };
    const b = h && h.o || {
        n2: 0
    };
    a.n2 = 7;
    console.log("logand", b.n2, a === b);
}
async function awaitTwice() {
    const p = (async ()=>({
            n3: 1
        }))();
    const a = await p;
    const b = await p;
    a.n3 = 7;
    console.log("awaitTwice", b.n3, a === b);
}
async function anyP() {
    const p = (async ()=>({
            n4: 1
        }))();
    const a = await Promise.any([
        p
    ]);
    const b = await p;
    a.n4 = 7;
    console.log("anyP", b.n4, a === b);
}
async function race() {
    const p = (async ()=>({
            n5: 1
        }))();
    const a = await Promise.race([
        p
    ]);
    const b = await p;
    a.n5 = 7;
    console.log("race", b.n5, a === b);
}
async function finallyP() {
    const p = Promise.resolve({
        n6: 1
    });
    const a = await p.finally(()=>{});
    const b = await p;
    a.n6 = 7;
    console.log("finallyP", b.n6, a === b);
}
async function fieldPromise() {
    class H {
        p = (async ()=>({
                n7: 1
            }))();
    }
    const h = new H();
    const a = await h.p;
    const b = await h.p;
    a.n7 = 7;
    console.log("fieldPromise", b.n7, a === b);
}
async function arrPromise() {
    const ps = [
        (async ()=>({
                n8: 1
            }))()
    ];
    const a = await ps[0];
    const b = await ps[0];
    a.n8 = 7;
    console.log("arrPromise", b.n8, a === b);
}
async function mapPromise() {
    const m = new Map();
    m.set("k", (async ()=>({
            n9: 1
        }))());
    const a = await m.get("k");
    const b = await m.get("k");
    a.n9 = 7;
    console.log("mapPromise", b.n9, a === b);
}
async function chain3() {
    let a;
    let b;
    let z;
    a = z = b = {
        n10: 1
    };
    a.n10 = 7;
    console.log("chain3", b.n10, a === b);
}
async function thisChain() {
    class H {
        p = {
            n11: 0
        };
        q = {
            n11: 0
        };
        r() {
            this.p = this.q = {
                n11: 1
            };
        }
    }
    const h = new H();
    h.r();
    const a = h.p;
    const b = h.q;
    a.n11 = 7;
    console.log("thisChain", b.n11, a === b);
}
async function objChain() {
    const st = {
        a: {
            n12: 0
        },
        b: {
            n12: 0
        }
    };
    st.a = st.b = {
        n12: 1
    };
    const a = st.a;
    const b = st.b;
    a.n12 = 7;
    console.log("objChain", b.n12, a === b);
}
async function nullishAssign2() {
    let q;
    const a = q ??= {
        n13: 1
    };
    const b = q;
    a.n13 = 7;
    console.log("nullishAssign2", b.n13, a === b);
}
async function andAssign() {
    let q = {
        n14: 0
    };
    const a = q &&= {
        n14: 1
    };
    const b = q;
    a.n14 = 7;
    console.log("andAssign", b.n14, a === b);
}
async function pushRet() {
    const xs = [];
    let a;
    xs.push(a = {
        n15: 1
    });
    const b = xs[0];
    a.n15 = 7;
    console.log("pushRet", b.n15, a === b);
}
async function litAssign() {
    let a;
    const o = {
        v: a = {
            n16: 1
        }
    };
    const b = o.v;
    a.n16 = 7;
    console.log("litAssign", b.n16, a === b);
}
async function arrLitAssign() {
    let a;
    const o = [
        a = {
            n17: 1
        }
    ];
    const b = o[0];
    a.n17 = 7;
    console.log("arrLitAssign", b.n17, a === b);
}
async function tupLitAssign() {
    let a;
    const o = [
        a = {
            n18: 1
        },
        2
    ];
    const b = o[0];
    a.n18 = 7;
    console.log("tupLitAssign", b.n18, a === b);
}
async function newAssign() {
    class B {
        v;
        constructor(v){
            this.v = v;
        }
    }
    let a;
    const bx = new B(a = {
        n19: 1
    });
    const b = bx.v;
    a.n19 = 7;
    console.log("newAssign", b.n19, a === b);
}
async function optChain() {
    const h = {
        o: {
            p: {
                n20: 1
            }
        }
    };
    const a = h?.o?.p;
    const b = h.o.p;
    if (!a) {
        throw new Error();
    }
    a.n20 = 7;
    console.log("optChain", b.n20, a === b);
}
async function allPP() {
    const p = (async ()=>({
            n21: 1
        }))();
    const [a, b] = await Promise.all([
        p,
        p
    ]);
    a.n21 = 7;
    console.log("allPP", b.n21, a === b);
}
async function arrInP() {
    const p = (async ()=>[
            {
                n22: 1
            },
            2
        ])();
    const [a] = await p;
    const [b] = await p;
    a.n22 = 7;
    console.log("arrInP", b.n22, a === b);
}
async function catchP() {
    const p = (async ()=>({
            n23: 1
        }))();
    const a = await p.catch(()=>({
            n23: 0
        }));
    const b = await p;
    a.n23 = 7;
    console.log("catchP", b.n23, a === b);
}
async function nullP() {
    const p = (async ()=>({
            n24: 1
        }))();
    const a = await p;
    const b = await p;
    a.n24 = 7;
    console.log("nullP", b.n24, a === b);
}
async function objInP() {
    const p = (async ()=>({
            v: {
                n25: 1
            }
        }))();
    const a = (await p).v;
    const b = (await p).v;
    a.n25 = 7;
    console.log("objInP", b.n25, a === b);
}
async function optP() {
    const h = {};
    const get = ()=>h.p ??= (async ()=>({
                n26: 1
            }))();
    const a = await get();
    const b = await get();
    a.n26 = 7;
    console.log("optP", b.n26, a === b);
}
async function paramP() {
    const get = async (q)=>{
        const x = await q;
        return x;
    };
    const p = (async ()=>({
            n27: 1
        }))();
    const a = await get(p);
    const b = await get(p);
    a.n27 = 7;
    console.log("paramP", b.n27, a === b);
}
async function patP() {
    const p = (async ()=>({
            v: {
                n28: 1
            }
        }))();
    const { v: a } = await p;
    const { v: b } = await p;
    a.n28 = 7;
    console.log("patP", b.n28, a === b);
}
async function resolveP() {
    const p = Promise.resolve({
        n29: 1
    });
    const a = await p;
    const b = await p;
    a.n29 = 7;
    console.log("resolveP", b.n29, a === b);
}
async function retP() {
    const p = (async ()=>({
            n30: 1
        }))();
    const get = ()=>p;
    const a = await get();
    const b = await get();
    a.n30 = 7;
    console.log("retP", b.n30, a === b);
}
async function retPA() {
    const p = (async ()=>({
            n31: 1
        }))();
    const get = async ()=>p;
    const a = await get();
    const b = await get();
    a.n31 = 7;
    console.log("retPA", b.n31, a === b);
}
async function pair() {
    return [
        1,
        2
    ];
}
async function tuplePromise() {
    const p = pair();
    const a = await p;
    const b = await p;
    a[0] = 7;
    console.log("tuplePromise", b[0], a === b);
}
async function main() {
    await assignExpr();
    await logand();
    await awaitTwice();
    await anyP();
    await race();
    await finallyP();
    await fieldPromise();
    await arrPromise();
    await mapPromise();
    await chain3();
    await thisChain();
    await objChain();
    await nullishAssign2();
    await andAssign();
    await pushRet();
    await litAssign();
    await arrLitAssign();
    await tupLitAssign();
    await newAssign();
    await optChain();
    await allPP();
    await arrInP();
    await catchP();
    await nullP();
    await objInP();
    await optP();
    await paramP();
    await patP();
    await resolveP();
    await retP();
    await retPA();
    await tuplePromise();
}
await main();
