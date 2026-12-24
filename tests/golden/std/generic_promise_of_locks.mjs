async function withScope(source, fn) {
    const scope = globalThis.__SCOPE__;
    if (!scope) {
        return fn();
    }
    let started = false;
    try {
        return await scope.run(source, ()=>{
            started = true;
            return fn();
        });
    } catch (err) {
        if (started) {
            throw err;
        }
        return fn();
    }
}
async function called(fn) {
    return fn();
}
async function id(r) {
    return r;
}
async function* each(xs) {
    for (const x of xs){
        yield x;
    }
}
function isPromise(r) {
    return r instanceof Promise;
}
function isResponse(r) {
    return r instanceof Response;
}
async function main() {
    const page = await withScope(new Request("http://a.test/"), async function handle() {
        return new Response("page");
    });
    console.log(page.status, await page.text());
    const now = await called(()=>new Response("now", {
            status: 201
        }));
    const later = await called(async ()=>new Response("later"));
    console.log(now.status, await now.text(), await later.text());
    const same = await id(new Response("same"));
    console.log(await same.text());
    for await (const r of each([
        new Response("a"),
        new Response("b")
    ])){
        console.log(await r.text());
    }
    console.log(isPromise(new Response("x")), isPromise(Promise.resolve(1)), isPromise(5));
    console.log(isResponse(new Response("x")), isResponse("x"));
    const held = Promise.resolve("held");
    console.log(await id(held), await called(()=>held));
}
main();
