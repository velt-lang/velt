// The Node twin of iterator_error_types_fit.velt.
class Count {
  n = 0;
  next() {
    this.n += 1;
    return this.n > 2 ? { done: true } : { value: this.n, done: false };
  }
}

function* nums() {
  yield 1;
}

function drain(it) {
  console.log(it.next());
}

drain(new Count());
drain(nums());
drain(new Count());
