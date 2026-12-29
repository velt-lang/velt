// Node twin of thrown_value_as_error.velt.
function thrower(x) {
    throw x;
}
function show(what, u) {
    console.log(what, typeof u, u === "a");
}
function asserted() {
    const real = new Error("real");
    try {
        thrower(real);
    } catch (e) {
        console.log(e.message, e === real, e === real);
    }
    try {
        thrower("a");
    } catch (e) {
        const x = e;
        const f = (q)=>q;
        console.log(x === e, e === x);
        show("variable", x);
        show("argument", f(e));
        show("or undefined", e);
        show("or null", e);
    }
    try {
        thrower(null);
    } catch (e) {
        const x = e;
        console.log(x);
    }
    try {
        thrower(undefined);
    } catch (e) {
        const x = e;
        console.log(x);
    }
}
function retry(x) {
    let last;
    for(let i = 0; i < 2; i++){
        try {
            thrower(x);
            return;
        } catch (e) {
            last = e;
        }
    }
    throw last;
}
function rethrown(x) {
    let last = null;
    try {
        thrower(x);
    } catch (e) {
        last = e;
    }
    if (last) {
        throw last;
    }
}
function inFinally(x) {
    let err;
    try {
        thrower(x);
    } catch (e) {
        err = e;
    } finally{
        if (err) {
            throw err;
        }
    }
}
async function rejects(x) {
    await null;
    throw x;
}
function logged(e) {
    show("by name", e);
    return 3;
}
async function run() {
    asserted();
    try {
        retry("a");
    } catch (e) {
        show("retry", e);
    }
    try {
        rethrown("a");
    } catch (e) {
        show("kept", e);
    }
    try {
        inFinally("a");
    } catch (e) {
        show("finally", e);
    }
    const n = await rejects("a").catch((e)=>{
        show("handler", e);
        return 1;
    });
    console.log(n, await rejects(new Error("r")).catch((e)=>e.message.length));
    console.log(await rejects("a").catch(logged));
    try {
        await rejects("a").catch((e)=>{
            throw e;
        });
    } catch (e) {
        show("thrown on", e);
    }
    try {
        await rejects("a");
    } catch (e) {
        show("awaited", e);
    }
}
run().then(()=>console.log("done"));
