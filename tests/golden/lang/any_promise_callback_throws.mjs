// The Node twin of tests/golden/lang/any_promise_callback_throws.velt; its .out is what Node 22 prints.
const one = Promise.resolve(1);
const failed = Promise.reject(new Error("first"));
class Coded extends Error {
    code = 7;
}
async function callbacks() {
    try {
        console.log(await one.then((v) => {
            throw new Error("u" + v);
        }));
    }
    catch (e) {
        console.log(e.message);
    }
    try {
        await one.then(() => {
            throw new Coded("coded");
        });
    }
    catch (e) {
        console.log(e instanceof Coded && e.code);
    }
    try {
        await one.then(() => 2).finally(() => {
            throw "a string";
        });
    }
    catch (e) {
        console.log(e);
    }
    try {
        await failed.catch((e) => {
            throw new Error(e.message + ", again");
        });
    }
    catch (e) {
        console.log(e.message);
    }
    // Taken by a later callback, passed on past one that takes values only.
    const last = await one
        .then(() => {
        throw new Error("skipped");
    })
        .then((v) => "value " + v)
        .catch((e) => "caught " + e.message);
    console.log(last);
    console.log(await one.then((v) => v + 1), await failed.catch((e) => e.message));
}
// An executor that calls what it is given.
const made = (f) => new Promise((ok, no) => {
    try {
        ok(f());
    }
    catch (e) {
        no(e);
    }
});
const refused = (e) => new Promise((ok, no) => no(e));
async function rejected() {
    for (const f of [
        () => 3,
        () => {
            throw new Error("made");
        },
        () => {
            throw new Coded("own");
        },
    ]) {
        try {
            console.log(await made(f));
        }
        catch (e) {
            console.log(e.message, e instanceof Coded);
        }
    }
    for (const e of [new Error("x"), "text", 5, null, undefined]) {
        try {
            await refused(e);
        }
        catch (r) {
            console.log(r instanceof Error ? r.message : r);
        }
    }
    made(() => {
        throw "thrown";
    }).catch((e) => console.log("callback", e));
    await made(() => 4).then((v) => console.log("value", v), () => console.log("never"));
    const { promise, reject } = Promise.withResolvers();
    const why = new Coded("resolvers");
    reject(why);
    try {
        await promise;
    }
    catch (e) {
        console.log(e.message);
    }
}
callbacks().then(rejected);
