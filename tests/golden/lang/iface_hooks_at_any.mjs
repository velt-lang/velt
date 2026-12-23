class Input {
    title = "input";
    focused = 0;
    focus() {
        this.focused++;
    }
}
function define(d) {
    d.mark = true;
    return d;
}
const show = define({
    created (el, { value }) {
        el.focus();
        el.title = value ? "on" : "off";
    },
    updated (el, { value, oldValue }) {
        if (value === oldValue) {
            throw new RangeError("same");
        }
        return el.title + " " + String(oldValue) + " -> " + String(value);
    }
});
const registry = new Map();
function register(name, d) {
    registry.set(name, d);
}
register("show", show);
function mount(name, el, value) {
    const d = registry.get(name);
    if (d && d.created) {
        d.created(el, {
            value
        });
    }
}
function update(name, el, value, oldValue) {
    const d = registry.get(name);
    try {
        if (d && d.updated) {
            console.log(d.updated(el, {
                value,
                oldValue
            }));
        }
    } catch (e) {
        console.log("caught", e.message);
    }
}
const input = new Input();
const literal = {
    title: "literal",
    calls: 0,
    focus () {
        this.calls++;
    }
};
mount("show", input, true);
mount("show", literal, false);
console.log(input.title, input.focused, literal.title, literal.calls);
update("show", input, false, true);
update("show", literal, true, true);
console.log(registry.get("show")?.mark, registry.get("none") === undefined);
const typed = {
    made (v) {
        const i = new Input();
        i.title = v;
        return i;
    },
    visit (el, f) {
        return f(el) + "!";
    },
    maybe (el) {
        return el ? el.title : "none";
    }
};
const uses = typed;
if (uses.made) {
    console.log(uses.made("made").title);
}
if (uses.visit) {
    console.log(uses.visit(new Input(), (el)=>el.title));
}
if (uses.maybe) {
    console.log(uses.maybe(undefined), uses.maybe(new Input()));
}
class Titles {
    handle(t) {
        t.focus();
        return "title " + t.title;
    }
}
const titles = new Titles();
const all = [
    titles
];
console.log(all[0].handle(input), input.focused);
