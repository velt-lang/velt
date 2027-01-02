// A plain error uses the enumerable keys of its actual class, even through Error.
// Only a subclass with its own way to write JSON needs a different writer.
class Complaint extends Error {
  z = "first";
  #hidden = 4;
  a = 3;

  get twice() {
    console.log("getter ran");
    return this.#hidden * 2;
  }
}

class Pending extends Complaint {
  later = true;
}

class Keyed extends Pending {
  toJSON(key) {
    return "key=" + key;
  }
}

class OtherKey extends Keyed {
  toJSON(key) {
    return "other=" + key;
  }
}

class Broken extends Complaint {
  toJSON(key) {
    throw new Error("failed at " + key);
  }
}

function report(value) {
  try {
    console.log(JSON.stringify({ problem: value }));
  } catch (e) {
    console.log(e.message);
  }
}

const plain = new Pending("not enumerable");
report(plain);
plain.name = "Pending";
report(plain);
report(new Keyed());
report(new OtherKey());
report(new Broken());
report(plain);
