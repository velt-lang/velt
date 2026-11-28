// check: no leaks
// `o as this` in a method declared `: this` (#3805): TypeScript does not check the cast, but a
// call of such a method gives back its receiver, so Velt checks at run time that `o` is the
// receiver, as its class downcasts are checked: the method returns it then, and another instance
// throws a `TypeError` ("type assertion failed"). Node returns the other instance there; this
// program only casts the receiver itself, so both print the same.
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
}
main();
