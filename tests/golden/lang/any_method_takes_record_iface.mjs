// A method taking a record, called through an `any` holding an object by an interface; the record
// it writes to is the argument itself (#5483).
class Im { use(o) { o.seen = 1; return o.server === false; } }
const u = new Im();
const a = { u };
const arg = { server: false, seen: 0 };
console.log(a.u.use(arg), arg.seen);
