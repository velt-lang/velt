// An object passed through `any` to a parameter typed as an object type and a `Record` (#5483).
function serve(o) { return o.server === false; }
const c = { use: serve };
const opts = { server: false };
console.log(c.use(opts), c.use({ server: false }));
