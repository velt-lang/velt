// check: no leaks
// A generic function reads a member of an intersection's part (`P & { extra: string }`) that is a
// getter of the class given: what the getter throws reaches the `catch` around the read, the
// function's caller, and the promise of an async function (#5583).
class Bad {
  get extra() {
    throw new Error("bad");
  }
}

class Good extends Bad {
           get extra() {
    return "good";
  }
}

class Third {
  n = 0;
  get extra() {
    this.n++;
    if (this.n === 3) {
      throw new RangeError(`read ${this.n}`);
    }
    return `ok ${this.n}`;
  }
}

class Of {
  value;
  constructor(value) {
    this.value = value;
  }
  get extra() {
    throw new TypeError(`of ${this.value}`);
  }
}

class Field {
  extra = "field";
}

function caught (p) {
  try {
    return p.extra;
  } catch (e) {
    return `caught ${(e).message}`;
  }
}

function optional (p) {
  try {
    return p.extra ?? "none";
  } catch (e) {
    return `caught ${(e).message}`;
  }
}

function bare (p) {
  return p.extra;
}

function destructured (p) {
  try {
    const { extra } = p;
    return extra;
  } catch (e) {
    return "caught";
  } finally {
    console.log("finally");
  }
}

async function later (p) {
  await null;
  return p.extra;
}

class Holder {
  p;
  constructor(p) {
    this.p = p;
  }
  read() {
    try {
      return this.p.extra;
    } catch (e) {
      return `caught ${(e).name}`;
    }
  }
}

console.log(caught (new Bad()), caught (new Good()), caught (new Good()));
const third = new Third();
console.log(caught (third), caught (third), caught (third), caught (third));
console.log(caught (new Of(3)), caught (new Of("s")));
console.log(caught (new Field()), caught ({ extra: "plain" }));
console.log(optional (new Bad()), optional (new Good()), optional (new Field()));
try {
  console.log(bare (new Bad()));
} catch (e) {
  console.log("outer", (e).message);
}
console.log(destructured (new Bad()), destructured (new Good()));
console.log(new Holder (new Bad()).read(), new Holder (new Good()).read());
console.log(await later (new Good()));
try {
  await later (new Bad());
} catch (e) {
  console.log("rejected", (e).message);
}
