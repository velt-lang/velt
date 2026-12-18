// Node twin of record_rest_fresh.velt.
import { isDeepStrictEqual } from "node:util";
function show(label, r) {
  console.log(label, Object.keys(r).join(","), JSON.stringify(r), "children" in r);
}

const props = { id: "a", class: "box", title: null, children: [1, 2] };

const { children, ...rest } = props;
show("newest", rest);
console.log("equal", isDeepStrictEqual(rest, { id: "a", class: "box", title: null }), isDeepStrictEqual(rest, props));
console.log("source", Object.keys(props).join(","), children.length);

const { class: cls, ...noClass } = props;
show("middle", noClass);
console.log("cls", cls);

const { missing, ...all } = props;
show("missing", all);
console.log("missing", missing === undefined);

const { id, class: c2, title, children: ch, ...none } = props;
show("none", none);
console.log("none equal", isDeepStrictEqual(none, {}));

rest.children = "again";
rest.extra = 1;
show("rewritten", rest);

const seen = [];
for (const [k, v] of Object.entries(rest)) {
  seen.push(k);
  if (k == "id") {
    delete rest.extra;
    rest.late = true;
  }
}
console.log("walk", seen.join(","));
show("after walk", rest);

const copy = { ...rest, more: 2 };
const { late, ...withoutLate } = copy;
show("copy", withoutLate);
console.log("late", late);
