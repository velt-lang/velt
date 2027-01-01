// Node twin of module_generic_fn_field.velt: tsc output (ES2022) with `main();` appended; prints
// module_generic_fn_field.out.
"use strict";
// A generic module function given by name where a function type is expected, with its type
// arguments inferred from that type (#4021's conversions of module constants keep it): a field
// initializer of a generic class (packages/http-router's `notFoundRoute: Route<V> = notFoundDefault`),
// a module constant and a local.
class Ctx {
    vars;
    constructor(vars) {
        this.vars = vars;
    }
}
async function fallback(c) {
    return `fallback ${c.vars}`;
}
function label(c) {
    return `label ${c.vars}`;
}
class App {
    notFound = fallback;
    name = label;
    async run(c) {
        return `${await this.notFound(c)} / ${this.name(c)}`;
    }
}
const numbers = fallback;
async function main() {
    console.log(await new App().run(new Ctx(1)));
    console.log(await new App().run(new Ctx("s")));
    console.log(await numbers(new Ctx(2)));
    const local = fallback;
    console.log(await local(new Ctx(true)));
}
main();
