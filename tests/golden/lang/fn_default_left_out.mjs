// A call leaves out a parameter written with only a default (#6915), where no type says what the
// function's parameters are: it is given for a type parameter, is an element of an array, or a
// class's field.
function id(f) {
    return f;
}
console.log(id((s, t = "d") => s + t)("a"));
const join = (s, t = "d") => s + t;
const same = id(join);
console.log(join("a"), same("a"), same("a", "b"));
function named(s, t = "q") {
    return s + t;
}
console.log(id(named)("a"));
const all = [join, named];
console.log(all[0]("z"), all[1]("z"), all[1]("z", "y"));
class Counter {
    n = 1;
    add = (x, by = 2) => {
        this.n += x * by;
        return this.n;
    };
    last = this.n;
    scale = id((x, by = 3, more = 4) => x * by + more);
}
class Named extends Counter {
    tell = (s = "n") => s + this.n;
}
const c = new Named();
console.log(c.add(1), c.add(1, 5), c.scale(2), c.scale(2, 4), c.scale(2, 4, 0), c.tell(), c.tell("m"), c.last);
export {};
