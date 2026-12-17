// Node twin of closure_capture_changed_record.velt.
let proc = null;
function setProc(p) {
  proc = p;
}
setProc((type, props, [stateObj, key], originalProps) => {
  const setValue = (v) => {
    stateObj[key] = v;
  };
  if (type === "input") {
    const existing = props["onUpdate:modelValue"];
    props["onUpdate:modelValue"] = (checked) => {
      if (checked) setValue(originalProps.value);
      if (existing) existing(checked);
    };
    return true;
  }
  return false;
});
const props = { "onUpdate:modelValue": (c) => console.log("before", c) };
const state = { v: 1 };
console.log(proc("input", props, [state, "v"], { value: 7 }));
props["onUpdate:modelValue"](true);
console.log(state.v);
// One record as both params: the closure reads the value stored after it.
const same = { value: 3 };
console.log(proc("input", same, [state, "v"], same));
same.value = 4;
same["onUpdate:modelValue"](true);
console.log(state.v);
