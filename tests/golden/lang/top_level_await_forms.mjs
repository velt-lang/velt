// More forms of a top-level initializer that awaits, each read by a function.
async function fetchUser(name) { await Promise.resolve(); return { name, tags: [name + "1"] }; }
function early() { return user.name; }
const user = await fetchUser("ann");
console.log(early());
class Shop { owner() { return user.name; } static all() { return user.tags.length; } }
console.log(new Shop().owner(), Shop.all());
let count = (await fetchUser("x")).tags.length + 1;
function bump() { count += user.tags.length; return count; }
console.log(bump(), bump());
const both = { u: await fetchUser("z"), k: [await Promise.resolve(1), 2] };
function read() { return both.u.name + both.k.join(); }
console.log(read());
const cond = (await Promise.resolve(false)) ? "yes" : await Promise.resolve("no");
function c() { return cond; }
console.log(c());
const json = JSON.parse(await Promise.resolve('{"a":[1,2]}'));
function j() { return json.a.length; }
console.log(j());
const maybe = (await Promise.resolve(null)) ?? "dflt";
const shout = maybe.toUpperCase();
function s() { return shout + maybe; }
console.log(s());
const fns = await Promise.all([Promise.resolve(1)]).then((x) => x.map((y) => y + 1));
function f() { return fns[0]; }
console.log(f());
