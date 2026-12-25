// Node twin of never_made_proxy_narrowed.velt.
function attempt(f) {
    try {
        return f();
    } catch (e) {
        return e;
    }
}
class NotFound extends Error {
    id;
    constructor(id){
        super(`no user ${id}`);
        this.id = id;
    }
}
class Forbidden extends Error {
}
function load(id) {
    if (id === "404") {
        throw new NotFound(id);
    }
    if (id === "403") {
        throw new Forbidden("admins only");
    }
    return `user ${id}`;
}
function show(id) {
    const r = attempt(()=>load(id));
    if (r instanceof NotFound) {
        return `missing ${r.id}`;
    }
    if (r instanceof Forbidden) {
        return `forbidden: ${r.message}`;
    }
    return r;
}
console.log(show("404"), show("403"), show("1"));
const results = [
    "1",
    "404"
].map((id)=>attempt(()=>load(id)));
for (const r of results){
    console.log(typeof r === "string" ? r : `error: ${r.message}`);
}
function wrap(t) {
    return new Proxy(t, {
        get: (o, k)=>o[k]
    });
}
function neverMade(x) {
    wrap(x);
    wrap(x);
}
if (performance.now() < 0) {
    neverMade(null);
}
