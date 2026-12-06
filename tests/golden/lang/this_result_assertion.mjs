// check: no leaks
// `o as this` in a method declared `: this` (#3805): TypeScript does not check the cast, but a
// call of such a method gives back its receiver, so Velt checks at run time that `o` is the
// receiver where the method returns it (`return o as this`, or a `const` holding the cast), as
// its class downcasts are checked; another instance fails with "type assertion failed", where
// Node returns it. A cast the method only uses (`peek`) is a plain cast, as in TypeScript. This
// program returns only the receiver itself, so both print the same.
class Node2 {
    n = 0;
    parent = null;
    self(o) {
        o.n++;
        return o;
    }
    viaAlias() {
        const me = this;
        const r = me;
        return r;
    }
    peek(o) {
        const x = o;
        console.log("peek " + x.n);
        return this;
    }
    rootOrSelf() {
        const p = this.parent ?? this;
        return p;
    }
}
class Leaf extends Node2 {
    leaf() {
        return "leaf " + this.n;
    }
}
function main() {
    const l = new Leaf();
    console.log(l.self(l).self(l).leaf());
    console.log(l.viaAlias().rootOrSelf().leaf(), l.rootOrSelf() === l);
    const other = new Node2();
    other.n = 7;
    console.log(l.peek(other).leaf());
}
main();
