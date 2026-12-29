function take(a) {
  return a;
}

function relay(a) {
  return take(a);
}

const a = [104, 105];
console.log(relay(a)[0], a.toString());
