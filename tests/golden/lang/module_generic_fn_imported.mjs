// Node twin of module_generic_fn_imported.velt: tsc output (ES2022) with `main();` appended, its
// two modules inlined; prints module_generic_fn_imported.out.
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
const typed = async (x) => x + 1;
const reFallback = fallback, reLabel = label, reTyped = typed;
const m = { fallback, label, typed };
// A generic module function of another module given by name where a function type is expected
// (imported, re-exported, through a namespace): its type arguments come from that type, as for
// one of the same module (module_generic_fn_field.velt). A module constant of another module
// converted to `=> any` stays the same function.
class App {
    imported = fallback;
    reexported = reFallback;
    viaNamespace = m.fallback;
    names = [label, reLabel, m.label];
    async run(c) {
        const parts = [await this.imported(c), await this.reexported(c), await this.viaNamespace(c)];
        for (const f of this.names) {
            parts.push(f(c));
        }
        return parts.join(" / ");
    }
}
const imported = fallback;
const reexported = reFallback;
const viaNamespace = m.fallback;
const anyTyped = typed;
const anyRe = reTyped;
const anyNs = m.typed;
async function main() {
    console.log(await new App().run(new Ctx(1)));
    console.log(await new App().run(new Ctx("s")));
    const c = new Ctx(2);
    console.log(await imported(c), await reexported(c), await viaNamespace(c));
    console.log(anyTyped === typed, anyRe === typed, anyNs === typed);
    console.log(await anyTyped(1), await anyRe(2), await anyNs(3));
}
main();
