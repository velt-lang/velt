# Errors

Every error is an `Error`. No type says what may be thrown: not a function type, not a promise, not
an iterator. Which functions can throw is found once, before code is made, so a function that can't
throw returns its result plainly and a call of it has no test (#7066).

It was different before: `catch (e)` had the exact union of what its `try` could throw, function
types and promises carried an error type, and the checker went over the program again until those
sets stopped growing. In a large program that was most of the time of a check: a program of twelve
components took 45 rounds, and one with deep layers was refused after 80.

## What a program writes

```ts
class HttpError extends Error { constructor(public status: number) { super("http " + status); } }

try {
  await load(url);
} catch (e) {              // e: Error
  if (e instanceof HttpError) {
    console.log(e.status);
  } else {
    throw e;
  }
}
```

- **`throw`** takes an `Error`. Another type is a compile error in a `.velt` file. In a `.ts` file,
  and for a value of type `any` or `unknown`, every value can be thrown.
- **`catch (e)`** gives an `Error`. A member `Error` doesn't have is a compile error whose note names
  the classes of the program that have it. A test whose answer is known for an `Error` (`if (e)`,
  `e === null`, `typeof e === "string"`, `switch (typeof e)`) compiles with a warning and gives the
  answer of the thrown value, as in Node. What takes `e` for another type (`e === "busy"`,
  `const s: string = e`) is a compile error.
- **`catch (e: unknown)`** and **`catch (e: any)`**, and every `catch (e)` in a `.ts` file, give the
  value that was thrown, as in JavaScript.
- **`throws A | B`** after a function is a check of its own body: what it throws itself, and what the
  clauses of the functions it calls name. It says nothing to a `catch`. **`throws never`** lets
  nothing out, so the body can't call a function value outside a `try`. In a function type it is a
  compile error: any function of that shape may be stored there.
- **Promises** are `Promise<T>`. `Promise<T, E>`, `new Promise<T, E>` and
  `Promise.withResolvers<T, E>` build with a warning that has the type to write, so that a package can
  be written for this version and the one before; the next version refuses them.
  `scripts/promise-errors` rewrites a project.
- **Rejection handlers** get what a `catch` would. `(e: HttpError) => …` is taken too: another reason
  rejects the promise with a `TypeError` whose `cause` is that reason.

## A thrown value that is no `Error`

It travels in a `ThrownValue`, a subclass of `Error` (std/lang/hooks/thrown.velt), so everything
below the checker sees one type.

- `thrownError(x)` wraps at the `throw` (velt_sema `body/expr/thrown_values.rs`); an `Error` passes
  through as it is.
- `thrownInside(e)` unwraps, at one place in the rules: where an `Error` becomes an `unknown` or
  `any`. A `catch (e: unknown)`, a handler that takes an `unknown` and a value put into an `any[]`
  all come by there. An `Error[]` read as `any[]` is not converted element by element, so it shows
  the wrapper.
- Nothing of the value is asked when it is thrown. `message`, `name` and `String(e)` ask when
  somebody reads them, and an error of the value's own `toString` or getter leaves a text in place
  of ending the program.
- An uncaught one is reported as Node reports the value (`throw "text"` prints `Uncaught text`).

The class brings the code that makes a text of any value. It is in a program only where something
that may be no `Error` is thrown or rejected with: velt_sema looks at the types of what every
`throw`, `reject`, `abort` and `error` is given, and an `any` whose origin it doesn't know counts.

## Which functions can throw

velt_vir `lower/can_throw` answers it for every function, function type, promise type and dispatch
slot, one yes or no each, from the checked bodies:

- A function throws where its body has a `throw`, or a call of one that throws, outside a `try` with a
  `catch`.
- The members of one dispatch slot have one answer, as their callers don't know which one runs.
- A function type has one answer: whether a function that throws is ever made a value of a type that
  may be it. A program where one closure of the type `(x: number) => number` throws pays for a test
  at every call through that type; that is the price of leaving errors out of the types.
- What is done with an `any` throws where something held as `any` can.
- What reads or writes a view of an object, an array or a record throws, as the object may hold another
  type's value by then, or be frozen.
- In `velt dev`, where the program has views, each function of the files that are edited counts as one that
  throws. Otherwise an edit that reads one more value could change the answer, and with it the code of
  every caller, which can't be swapped while it runs.

The code of a function and of its callers must agree, so whatever asks "may this throw" asks there. A
function found to throw while its code is made, though the answer was no, is noted, and the lowering
runs again with the right answer. `VELT_CAN_THROW=why` prints the reason for each answer and names the
functions that were missed; `VELT_CAN_THROW=strict`, under which the golden tests run, makes a miss an
internal error.

## In the encodings

`FnDef::throws` is `Some(Error)` or `None`, and what the checker finds is what may be thrown at most;
code is made from `can_throw`'s answer. A throwing function returns `Result<ret, Error>`, and a
promise's slot has room for an error only where a promise of its type can reject.

A runtime fault (an index out of range, a division by zero, `x!` of `null`) is a panic, not an error:
no `catch` takes it. The faults Node reports as a `TypeError` in what is done with an `any` are errors
like any other: a `catch` of the function takes them, or one further up the calls.
