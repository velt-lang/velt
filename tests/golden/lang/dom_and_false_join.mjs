// Node twin of dom_and_false_join.velt: the same program with its types removed.
// The false branch of `&&` narrows `lib.dom` interfaces as `||`'s true branch does (#4000,
// `dom_instanceof_join`): after `if (!(e instanceof HTMLInputElement) && !(e instanceof
// HTMLTextAreaElement)) return;`, `e` is one of the two, so `value` is on it, as under `tsc`. On a
// server the test throws `ReferenceError` as on Node, so nothing after it runs.
function setValue(e, v) {
    if (!(e instanceof HTMLInputElement) && !(e instanceof HTMLTextAreaElement))
        return "skipped";
    e.value = v;
    return e.tagName + " " + e.value;
}
function focusOrSkip(el) {
    if (el === null || (!(el instanceof HTMLElement) && !(el instanceof SVGElement))) {
        return "not focusable";
    }
    el.focus();
    return el.tagName;
}
function report(f) {
    try {
        console.log(f());
    }
    catch (e) {
        console.log(e.name + ": " + e.message);
    }
}
report(() => focusOrSkip(null));
report(() => setValue(document.createElement("input"), "x"));
report(() => focusOrSkip(document.createElement("div")));
