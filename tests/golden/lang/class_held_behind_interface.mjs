// A generic object seen as an interface goes into an any: the class of what it holds has its static members.
class Parcel {
    static label = "parcel";
}
class Box {
    inner;
    constructor(inner){
        this.inner = inner;
    }
    size() {
        return 1;
    }
}
function show(b) {
    const x = b;
    console.log(x.inner.constructor.label);
}
show(new Box(new Parcel()));
