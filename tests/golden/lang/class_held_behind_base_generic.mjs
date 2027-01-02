// A generic object seen as its base class goes into an any: the class of what it holds has its static members.
class Parcel {
    static label = "parcel";
}
class Base {
}
class Box extends Base {
    inner;
    constructor(inner){
        super();
        this.inner = inner;
    }
}
function show(b) {
    const x = b;
    console.log(x.inner.constructor.label);
}
show(new Box(new Parcel()));
