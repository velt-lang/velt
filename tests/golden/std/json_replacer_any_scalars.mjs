const rows = [
    { id: 1, name: "kid", on: true, tags: ["a", "b"], at: { x: 1.5, y: -2 } },
    { id: 2, name: "adult", on: false, tags: [], at: { x: 0, y: 3 } },
];
const kinds = [];
console.log(JSON.stringify(rows, (k, v) => {
    kinds.push(`${k}:${typeof v}`);
    return v;
}));
console.log(kinds.join(" "));
console.log(JSON.stringify(rows, (k, v) => (typeof v === "number" ? v * 10 : v)));
console.log(JSON.stringify(rows, (k, v) => (typeof v === "string" ? v.toUpperCase() : v)));
console.log(JSON.stringify(rows, (k, v) => (v === "kid" ? undefined : v)));
console.log(JSON.stringify(rows, (k, v) => (typeof v === "boolean" ? (v ? "yes" : "no") : v)));
console.log(JSON.stringify(rows, (k, v) => (k === "id" ? v + 100 : v), 1));
console.log(JSON.stringify({ s: "x", n: 2, b: true }, (k, v) => (typeof v === "object" ? v : `${typeof v}`)));
