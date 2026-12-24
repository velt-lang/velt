var S = /*#__PURE__*/ function(S) {
    S["On"] = "on";
    S["Off"] = "off";
    return S;
}(S || {});
var N = /*#__PURE__*/ function(N) {
    N[N["A"] = 1] = "A";
    N[N["B"] = 2] = "B";
    return N;
}(N || {});
function f(k) {
    if (k === 0) {
        throw "off";
    }
    if (k === 1) {
        throw "on";
    }
    if (k === 2) {
        throw "zz";
    }
    if (k === 3) {
        throw "on";
    }
}
function g(k) {
    if (k === 0) {
        throw 1;
    }
    if (k === 1) {
        throw 2;
    }
    if (k === 2) {
        throw 9;
    }
    if (k === 3) {
        throw 2;
    }
}
{
    for(let k = 0; k < 4; k++){
        try {
            f(k);
        } catch (e) {
            console.log(e === "on", e !== "on", e === "zz", e === "on", e !== "on", e === "off", "on" === e, "on" === e);
        }
    }
}{
    for(let k = 0; k < 4; k++){
        try {
            g(k);
        } catch (e) {
            console.log(e === 2, e !== 2, e === 9, e === 2, e !== 2, e === 1, 1 === e, e === 1.5);
        }
    }
}{
    for(let k = 0; k < 4; k++){
        try {
            f(k);
        } catch (e) {
            switch(e){
                case "on":
                    console.log("on");
                    break;
                case "off":
                    console.log("Off");
                    break;
                default:
                    console.log("d", e);
            }
            switch(e){
                case "on":
                    console.log("On");
                    break;
                case "off":
                    console.log("off");
                    break;
                case "zz":
                    console.log("zz");
            }
        }
    }
}{
    for(let k = 0; k < 4; k++){
        try {
            g(k);
        } catch (e) {
            switch(e){
                case 2:
                    console.log("two");
                    break;
                case 1:
                    console.log("A");
                    break;
                default:
                    console.log("d", e);
            }
            switch(e){
                case 2:
                    console.log("B");
                    break;
                case 1:
                    console.log("one");
                    break;
                case 9:
                    console.log("nine");
            }
        }
    }
}{
    const h = async (k)=>{
        await null;
        f(k);
        g(k);
        return 0;
    };
    for(let k = 0; k < 4; k++){
        try {
            await h(k);
        } catch (e) {
            console.log(e === "on", e === "on", e === 2, e === 2, e == "on", e == 2);
        }
    }
    await h(1).catch((e)=>console.log(e === "on"));
}{
    for(let k = 0; k < 4; k++){
        try {
            f(k);
        } catch (e) {
            const t = "on";
            const s = "on";
            let u = k ? "on" : "on";
            console.log(e === t, e === s, e === u, [
                "on",
                "x"
            ].includes(e), [
                "on"
            ].includes(e), new Set([
                "on"
            ]).has(e), Object.is(e, "on"));
        }
    }
}{
    for(let k = 0; k < 4; k++){
        try {
            f(k);
        } catch (e) {
            if (e === "on") {
                console.log("same", e.length, typeof e);
            } else if (e === "off") {
                console.log("off", e);
            } else {
                console.log("else", e);
            }
            if (e === "on" || e === "zz") {
                console.log("either", e);
            }
            if (e !== "on" && e !== "off") {
                console.log("neither", e);
            }
        }
    }
}{
    for(let k = 0; k < 4; k++){
        try {
            g(k);
        } catch (e) {
            if (typeof e === "number") {
                console.log(e === 2, e === 2, e + 1, e < 2, e > 1);
            }
            const m = e === 2 ? "t" : e === 1 ? "a" : "o";
            console.log(m);
        }
    }
    const q = [
        {
            v: "on"
        },
        {
            v: 2
        }
    ];
    for (const x of q){
        console.log(x.v === "on", x.v === 2);
    }
}{
    class E1 {
        c;
        constructor(c){
            this.c = c;
        }
    }
    const es = [
        new E1("on"),
        new E1("on"),
        new E1("w")
    ];
    for (const x of es){
        console.log(x.c === "on", x.c === "on", x.c === "w");
        switch(x.c){
            case "on":
                console.log("1");
                break;
            default:
                console.log("2");
        }
    }
    try {
        throw es[1].c;
    } catch (e) {
        console.log(e === "on", e === "on");
    }
}{
    for(let k = 0; k < 4; k++){
        try {
            f(k);
        } catch (e) {
            switch(e){
                case "on":
                    console.log(e.length, e.toUpperCase());
                    break;
                case "off":
                case "zz":
                    console.log(e.charAt(0));
                    break;
                default:
                    console.log("d", e);
            }
        }
    }
    for(let k = 0; k < 4; k++){
        try {
            g(k);
        } catch (e) {
            switch(e){
                case 2:
                    console.log(e + 1);
                    break;
                case 1:
                case 9:
                    console.log(e.toFixed(1));
                    break;
                default:
                    console.log("d", e);
            }
            if (e === 2) {
                const z = e;
                console.log(z * 2);
            }
        }
    }
}
