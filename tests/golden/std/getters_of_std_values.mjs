// Values of std's classes whose getters only std's own code reads, printed and stringified by their
// types, without an `any`; and an entry whose class a class of a module loaded for it extends.
const { href, ...rest } = new URL("http://a.b:81/c");
console.log(href, Object.keys(rest).length);
console.log(new URL("http://a.b:81/c?d=1#e"));
console.log(/(?<y>\d+)/.exec("in 2024"));
console.log(JSON.stringify(/(?<y>\d+)/.exec("in 2024")));
const e = performance.mark("a", { detail: { n: [1] } });
console.log(e.name, new Blob(["abc"]).size);
