function escapeAttr(s) {
    return s.replaceAll("&", "&amp;").replaceAll("\"", "&quot;");
}

function serializeAttrs(obj) {
    return Object.entries(obj)
        .filter(([k, v]) => v !== undefined && v !== false && k !== "priority")
        .map(([k, v]) => (v === true ? escapeAttr(k) : `${escapeAttr(k)}="${escapeAttr(String(v))}"`))
        .join(" ");
}

const configs = [];
const ctx = { last: null };
function useHead(c) {
    configs.push(c);
    ctx.last = c;
}

function render(configs) {
    const out = [];
    let base;
    for (const c of configs) {
        if (c.base) base = c.base;
        for (const m of c.meta ?? []) out.push(`<meta ${serializeAttrs(m)}>`);
        for (const s of c.script ?? []) {
            const { innerHTML, ...rest } = s;
            out.push(`<script ${serializeAttrs(rest)}>${innerHTML ?? ""}</script>`);
        }
    }
    if (base) out.push(`<base ${serializeAttrs(base)}>`);
    return out.join("\n");
}

useHead({
    meta: [{ name: "description", content: 'a "quoted" & text' }, { charset: "utf-8" }],
    script: [{ src: "/app.js", type: "module", innerHTML: "go()" }],
    base: { target: "_blank", href: "/root/" },
});
useHead({ meta: [{ property: "og:title", content: "T" }] });

const slots = Object.create(null);
slots.default = 1;
function same(a, b) {
    return a === b;
}
console.log(same(slots, slots), same(slots, 1));
console.log(render(configs));

function serThen(obj, before) {
    before();
    return serializeAttrs(obj);
}
const late = { name: "late" };
console.log(serThen(late, () => console.log("before")));
late.name = "later";
console.log(late.name);
