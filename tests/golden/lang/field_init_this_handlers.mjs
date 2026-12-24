// The program of field_init_this_handlers.velt, without its types.
class Emitter {
    handlers = [];
    on = (h)=>{
        this.handlers.push(h);
        return this.handlers.length;
    };
    emit = (s)=>this.handlers.forEach((h)=>h(s));
}
const e = new Emitter();
e.on((s)=>console.log("one", s));
console.log(e.on((s)=>console.log("two", s)));
e.emit("a");
const loose = e;
loose.emit("b");
class Fails {
    v = this.fail();
    fail() {
        throw new RangeError("not made");
    }
}
try {
    new Fails();
} catch (e) {
    console.log(e.message);
}
