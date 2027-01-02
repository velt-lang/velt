// A buffered channel with one free place. The sent job is never called.
class Token {
  value = 42;
  [Symbol.dispose]() {}
}
class Parcel {
  queue = [];
  byName = new Map();
  add(f) {
    this.queue.push(f);
    this.byName.set("one", f);
  }
}
const box = new Parcel();
box.add(async () => {});
const channel = [];
console.log(channel.push(box) === 1);
const token = new Token();
const item = { read: () => token.value };
const jobs = [async () => {
  await null;
  console.log(item.read());
}];
await jobs[0]();
