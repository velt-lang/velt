const events = [new Event("a"), new Event("b")];
events[0].label = "in an array";
console.log(events.map((e) => e.label ?? "none").join(), events[0].type);

const map = new Map([["k", 1]]);
if (typeof map !== "string") map.label = "of a union";
console.log(typeof map !== "string" ? map.label : "text", map.size);

const box = { it: new URL("http://a.b/"), n: 1 };
box.it.label = "in a field";
box.n = 2;
console.log(box.it.label, box.n, box.it.href);
console.log(box.it.label);
