// A method taking a record, called through an `any` that holds the instance of a subclass by its
// base class (#5483).
class Base { id = 1; }
class Sub extends Base { use(o) { return o.server === false; } }
const b = new Sub();
const a = b;
console.log(a.use({ server: false }));
