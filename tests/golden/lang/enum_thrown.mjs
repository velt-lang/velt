var Str = /*#__PURE__*/ function(Str) {
    Str["On"] = "on";
    Str["Off"] = "off";
    return Str;
}(Str || {});
var Num = /*#__PURE__*/ function(Num) {
    Num[Num["A"] = 0] = "A";
    Num[Num["B"] = 1] = "B";
    return Num;
}(Num || {});
{
    function fail(k) {
        if (k === 1) {
            throw "off";
        }
        if (k === 2) {
            throw "text";
        }
    }
    for (const k of [
        0,
        1,
        2
    ]){
        try {
            fail(k);
            console.log("none");
        } catch (e) {
            console.log(`${e}`, e === "off", e === "text", e === "off", typeof e);
        }
    }
}{
    function fail(k) {
        if (k === 1) {
            throw 1;
        }
        if (k === 2) {
            throw 7;
        }
        if (k === 3) {
            throw new Error("x");
        }
    }
    for (const k of [
        0,
        1,
        2,
        3
    ]){
        try {
            fail(k);
            console.log("none");
        } catch (e) {
            console.log(String(e), e === 1, e === 7, e === 1, typeof e, e instanceof Error);
        }
    }
}{
    function a(k) {
        if (k === 1) {
            throw "off";
        }
    }
    function b(k) {
        if (k === 2) {
            throw "text";
        }
    }
    function c(k) {
        a(k);
        b(k);
        return k;
    }
    for (const k of [
        0,
        1,
        2
    ]){
        try {
            console.log(c(k));
        } catch (e) {
            console.log(e, e === "off", e === "text");
            if (typeof e === "string") {
                console.log(e.length);
            }
        }
    }
}{
    const f = async function(k) {
        await null;
        if (k === 1) {
            throw "off";
        }
        if (k === 2) {
            throw "text";
        }
        return k;
    };
    for (const k of [
        0,
        1,
        2
    ]){
        try {
            console.log(await f(k));
        } catch (e) {
            console.log(e, e === "off", typeof e);
        }
    }
    await f(1).catch((e)=>console.log("c", e));
    await f(2).catch((e)=>console.log("c", e));
    console.log(await Promise.allSettled([
        f(1),
        f(2)
    ]));
}{
    const g = (k)=>{
        try {
            if (k === 1) {
                throw "off";
            }
            if (k === 2) {
                throw "text";
            }
            if (k === 3) {
                throw 1;
            }
            if (k === 4) {
                throw 7;
            }
            return "none";
        } catch (e) {
            return `${e} ${e === "off"} ${e === "text"} ${e === 1} ${e === 7} ${typeof e}`;
        }
    };
    for(let k = 0; k < 5; k++){
        console.log(g(k));
    }
}{
    function mk(k) {
        return k ? "on" : "zz";
    }
    function f(k) {
        throw mk(k);
    }
    for (const k of [
        0,
        1
    ]){
        try {
            f(k);
        } catch (e) {
            console.log(e, e === "on", e === "zz");
        }
    }
    const es = [
        "off",
        "q"
    ];
    for (const x of es){
        try {
            throw x;
        } catch (e) {
            console.log(e, e === "off");
        }
    }
}{
    function f(k) {
        try {
            if (k) {
                throw "off";
            }
            throw "text";
        } catch (e) {
            if (e === "off") {
                throw e;
            }
            throw `${e}!`;
        } finally{
            console.log("fin");
        }
    }
    for (const k of [
        0,
        1
    ]){
        try {
            f(k);
        } catch (e) {
            console.log(e);
        }
    }
}{
    const i = {
        go (k) {
            if (k) {
                throw "off";
            }
            throw "text";
        }
    };
    for (const k of [
        0,
        1
    ]){
        try {
            i.go(k);
        } catch (e) {
            console.log(e, e === "off");
        }
    }
    const cbs = [
        (k)=>{
            if (k) {
                throw "on";
            }
            throw "a";
        },
        ()=>{
            throw 3;
        }
    ];
    for (const cb of cbs){
        for (const k of [
            0,
            1
        ]){
            try {
                cb(k);
            } catch (e) {
                console.log(e);
            }
        }
    }
}{
    function* gen(k) {
        yield 1;
        if (k) {
            throw "off";
        }
        throw "text";
    }
    for (const k of [
        0,
        1
    ]){
        try {
            for (const x of gen(k)){
                console.log(x);
            }
        } catch (e) {
            console.log(e, e === "off");
        }
    }
    [
        1,
        2
    ].forEach((k)=>{
        try {
            [
                k
            ].map((x)=>{
                if (x === 1) {
                    throw "on";
                }
                throw "m";
            });
        } catch (e) {
            console.log(e);
        }
    });
}{
    function r(k) {
        try {
            if (k) {
                throw "off";
            }
            throw "text";
        } catch (e) {
            if (typeof e === "string") {
                return e.toUpperCase() + e.length + (e === "off");
            }
            return "?";
        }
    }
    console.log(r(0), r(1));
    function n(k) {
        try {
            if (k === 1) {
                throw 1;
            }
            if (k === 2) {
                throw "s";
            }
            throw 5;
        } catch (e) {
            if (typeof e === "number") {
                return e + 1;
            }
            return -1;
        }
    }
    console.log(n(0), n(1), n(2));
}{
    function r(k) {
        try {
            if (k === 1) {
                throw "off";
            }
            if (k === 2) {
                throw new Error("x");
            }
            throw "text";
        } catch (e) {
            if (typeof e !== "string") {
                return "E";
            }
            const s = e;
            const t = [
                e,
                e + "!"
            ];
            return s + t.join() + (e in {
                off: 1
            });
        }
    }
    console.log(r(0), r(1), r(2));
}
