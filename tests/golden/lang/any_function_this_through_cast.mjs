// Node twin of any_function_this_through_cast.velt: its .out is this program's output.

let current = null;

function useAsyncOnServer(key) {
  const loads = this._loads;
  loads.push(key);
  return `${this.__id}:${key}:${loads.length}`;
}

function make(id) {
  const init = {
    props: {},
    parent: null,
    _loads: [],
    __id: id,
    _useAsync: useAsyncOnServer,
  };
  return init;
}

function useData(key) {
  const instance = current;
  if ((instance)._useAsync) {
    return (instance)._useAsync(key);
  }
  return "client";
}

current = make(7);
console.log(useData("a"), useData("b"));
const v = make(8);
current = v;
console.log(useData("c"));

function use(c) {
  current = c;
}
const source = {
  props: {},
  parent: null,
  _loads: [],
  __id: 9,
  _useAsync: useAsyncOnServer,
  _count: function () {
    this.__id++;
    return this.__id;
  },
};
use(source);
console.log(useData("d"), useData("e"));
const held = current;
console.log(held._count(), held.__id, useData("f"));
