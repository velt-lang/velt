// The Node twin of tests/golden/lang/never_operand.velt; its .out is what Node 22 prints.
let n = 0;
const order = [];
function boom() {
    n++;
    throw new Error("boom " + n);
}
function tick(s) {
    order.push(s);
    return s;
}
function id(x) {
    return x;
}
function three(a, b, c) {
    return a + b + c;
}
function assertNever(x) {
    throw new Error("unexpected " + x);
}
class Box {
    v;
    constructor(v){
        this.v = v;
    }
    get(x) {
        return this.v + x;
    }
}
class Other {
}
function run(w, f) {
    order.length = 0;
    try {
        f();
        console.log(w, "returned");
    } catch (e) {
        console.log(w, e.message, "[" + order.join(",") + "]");
    }
}
function operators() {
    run("neg", ()=>{
        console.log(-boom());
    });
    run("plus", ()=>{
        console.log(+boom());
    });
    run("bitnot", ()=>{
        console.log(~boom());
    });
    run("not", ()=>{
        console.log(!boom());
    });
    run("typeof", ()=>{
        console.log(typeof boom());
    });
    run("void", ()=>{
        console.log(void boom());
    });
    run("nested", ()=>{
        console.log(1 + - -boom());
    });
    run("add", ()=>{
        console.log(tick("a") + tick("b") + boom() + tick("c"));
    });
    run("mul", ()=>{
        console.log(2 * boom());
    });
    run("lt", ()=>{
        console.log(1 < boom());
    });
    run("eq", ()=>{
        console.log(1 === boom());
    });
    run("and", ()=>{
        console.log(boom() && 1);
    });
    run("or right", ()=>{
        const f = n < 0;
        console.log(f || boom());
    });
    run("nullish", ()=>{
        console.log(boom() ?? 1);
    });
    run("cond", ()=>{
        console.log(boom() ? 1 : 2);
    });
    run("cond arm", ()=>{
        const c = n >= 0;
        console.log(1 + (c ? boom() : 2));
    });
    run("assign", ()=>{
        let v = 1;
        v = -boom();
        console.log(v);
    });
    run("compound", ()=>{
        const a = [
            1
        ];
        a[0] += boom();
        console.log(a);
    });
}
function places() {
    run("index", ()=>{
        const v = boom()[0];
        console.log(v);
    });
    run("index key", ()=>{
        const a = [
            1,
            2
        ];
        console.log(a[boom()]);
    });
    run("index write", ()=>{
        const a = [
            1
        ];
        a[boom()] = 2;
        console.log(a);
    });
    run("member", ()=>{
        const v = boom().length;
        console.log(v);
    });
    run("method", ()=>{
        console.log(boom().toString());
    });
    run("optional", ()=>{
        console.log(boom()?.x);
    });
    run("non-null", ()=>{
        console.log(boom());
    });
    run("in", ()=>{
        console.log("a" in boom());
    });
    run("in key", ()=>{
        console.log(boom() in {
            a: 1
        });
    });
    run("instanceof", ()=>{
        console.log(boom() instanceof Other);
    });
    run("as any", ()=>{
        console.log(boom());
    });
}
function calls() {
    run("arg", ()=>{
        console.log(id(boom()));
    });
    run("args", ()=>{
        console.log(three(tick("x"), boom(), tick("z")));
    });
    run("nested arg", ()=>{
        console.log(id(id(boom())));
    });
    run("callee", ()=>{
        const f = boom();
        console.log(f(1));
    });
    run("callee cast", ()=>{
        console.log(boom()(1));
    });
    run("rest arg", ()=>{
        console.log(Math.max(1, boom()));
    });
    run("method arg", ()=>{
        console.log(new Box(1).get(boom()));
    });
    run("new arg", ()=>{
        console.log(new Box(boom()).v);
    });
    run("spread arg", ()=>{
        console.log(new Box(...boom()).v);
    });
    run("spread rest", ()=>{
        console.log(Math.max(...boom()));
    });
}
function literals() {
    const s = "ab";
    run("template", ()=>{
        console.log(`a${boom()}b`);
    });
    run("template later", ()=>{
        console.log(`${s.repeat(2)}-${tick("t")}-${boom()}`);
    });
    run("array", ()=>{
        console.log([
            s.repeat(2),
            boom(),
            3
        ]);
    });
    run("array nested", ()=>{
        console.log([
            1,
            [
                2,
                boom()
            ]
        ]);
    });
    run("spread", ()=>{
        console.log([
            tick("p"),
            ...boom()
        ]);
    });
    run("object", ()=>{
        console.log({
            a: s.repeat(2),
            b: boom()
        });
    });
    run("object spread", ()=>{
        console.log({
            ...boom()
        });
    });
}
function conversions() {
    run("Number", ()=>{
        console.log(Number(boom()) + 1);
    });
    run("String", ()=>{
        console.log(String(boom()).length);
    });
    run("Boolean", ()=>{
        console.log(!Boolean(boom()));
    });
    run("BigInt", ()=>{
        console.log(BigInt(boom()));
    });
    run("Symbol", ()=>{
        console.log(Symbol(boom()).toString());
    });
    run("Object.keys", ()=>{
        console.log(Object.keys(boom()));
    });
    run("JSON", ()=>{
        console.log(JSON.stringify(boom()));
    });
}
function statements() {
    run("array pattern", ()=>{
        const [a] = boom();
        console.log(a);
    });
    run("object pattern", ()=>{
        const { x } = boom();
        console.log(x);
    });
    run("for of", ()=>{
        for (const x of boom())console.log(x);
    });
    run("if", ()=>{
        if (boom()) console.log(1);
    });
    run("while", ()=>{
        while(boom())console.log(1);
    });
    run("switch", ()=>{
        switch(boom()){
            case 1:
                console.log(1);
        }
    });
    run("throw", ()=>{
        throw boom();
    });
    const t = n >= 0 ? "a" : "b";
    run("assertNever", ()=>{
        switch(t){
            case "a":
                console.log("is a");
                break;
            case "b":
                console.log("is b");
                break;
            default:
                assertNever(t);
        }
    });
}

function dynamics() {
    const o = {
        a: 1
    };
    run("any key", ()=>{
        console.log(o[boom()]);
    });
    run("any key typeof", ()=>{
        console.log(typeof o[boom()]);
    });
    run("any key write", ()=>{
        o[boom()] = 1;
    });
    run("any key write value", ()=>{
        console.log(o[boom()] = 1);
    });
    run("any key compound", ()=>{
        o[boom()] += 1;
    });
    run("any key update", ()=>{
        console.log(o[boom()]++);
    });
    run("any key nullish", ()=>{
        o[boom()] ??= 1;
    });
    run("any member compound", ()=>{
        o.a += boom();
    });
    run("any key compound value", ()=>{
        console.log(o[tick("k")] += boom());
    });
    run("any variable compound", ()=>{
        let x = 1;
        x -= boom();
        console.log(x);
    });
    run("any element compound", ()=>{
        const xs = [
            1
        ];
        xs[0] *= boom();
        console.log(xs);
    });
    const a = [
        1,
        2
    ];
    run("Array.from", ()=>{
        console.log(Array.from(boom()));
    });
    run("Array.from f", ()=>{
        console.log(Array.from(boom(), (x)=>x + 1));
    });
    run("Array.from of f", ()=>{
        console.log(tick("x"), Array.from(a, boom()), tick("z"));
    });
    run("defineProperty", ()=>{
        console.log(Object.defineProperty(boom(), "x", {
            value: 1
        }));
    });
    run("defineProperty key", ()=>{
        console.log(Object.defineProperty({
            a: 1
        }, boom(), {
            value: 1
        }));
    });
    const t = {
        a: 1,
        b: 2
    };
    run("assign", ()=>{
        console.log(Object.assign(boom(), {
            a: 1
        }));
    });
    run("assign source", ()=>{
        try {
            Object.assign(t, {
                a: 3
            }, boom(), {
                b: 4
            });
        } finally{
            console.log("t", t.a, t.b);
        }
    });
    run("assign in args", ()=>{
        console.log(tick("x"), Object.assign(t, boom()), tick("z"));
    });
    const inc = (x)=>{
        tick("inc");
        x++;
        tick("after");
    };
    run("never update", ()=>{
        inc(boom());
    });
    const dec = (x)=>{
        tick("dec");
        console.log(--x);
    };
    run("never update value", ()=>{
        dec(boom());
    });
}

async function awaits() {
    const s = "ab";
    try {
        console.log(await boom());
    } catch (e) {
        console.log("await", e.message);
    }
    try {
        console.log(s.repeat(2), await boom(), s.repeat(3));
    } catch (e) {
        console.log("await middle", e.message);
    }
    try {
        console.log(1 + await boom());
    } catch (e) {
        console.log("await add", e.message);
    }
    try {
        console.log(`a${await boom()}`);
    } catch (e) {
        console.log("await template", e.message);
    }
    try {
        const v = await boom();
        console.log(v);
    } catch (e) {
        console.log("await let", e.message);
    }
}
operators();
places();
calls();
literals();
conversions();
statements();
dynamics();
awaits().then(()=>console.log("done", n));
