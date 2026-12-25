// The Node twin of object_iface_field_view_absent.velt.
const counter = {
    n: 1
};
const h = {
    counter,
    run: ()=>{}
};
console.log(JSON.stringify(h.counter), Object.keys(h.counter));
if (h.counter.n > 5) h.counter.label = "x";
console.log(h.counter.n, counter.n);
h.counter.label = "y";
h.counter.n = 7;
console.log(counter, Object.keys(h.counter), h.counter === counter);
