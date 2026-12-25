// An `any` as a record with named members (`{ n: number } & Record<string, unknown>`) is the one
// object, as it is as a plain record: writes reach it, and two conversions are equal (#5483). A
// required named member reads as its own type, also read off the cast.
function serve(o) { o.server = true; o.n = o.n + 1; return o; }
const c = { use: serve };
const opts = { server: false, n: 1 };
const r = c.use(opts);
console.log(opts.server, opts.n, r === opts, r.server);
const rec = { n: 5 };
const q = c.use(rec); console.log(rec.n, rec.server, q === rec);
opts.n = 40; const x = (opts); console.log(x.n, x === r, x.nope);
for (const k in x) console.log(k, x[k]);
{
function serve(o) { return o.server === false; }
const opts = { server: false };
console.log(serve(opts), serve({ server: false }), serve(opts));
}
{
const x = { server: false };
const o = x;
console.log(o.server, Object.keys(o).join());
const p = x;
console.log(p.server);
}
{
const r = { n: 4, f: (x) => x * 2, z: 'z' };
const a = r;
console.log((a).n + 1, (a)["n"] * 3, (a).z, (r).n + 1);
}
