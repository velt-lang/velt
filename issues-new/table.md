# velt/issues-070-new: open issues >= 7000, sorted 2 Jan on main 879e1d9e8b
Programs: branch claude/issues-070-programs, issues-new/<program>.velt with out/<name>/{main,v6,node}. MUST has the milestone 0.7.0, LATER after 0.7.0, NICE none.
number | what | program (under the class it has)

## MUST
#8533 | change in a task under a condition lost (#8520) | prog/8533_0 prog/8533_1
#8518 | read in read waits for ever | hand3/8518b prog/8518_0
#8491 | Object.assign of an undefined field stops (small); symbol key becomes a text | hand/8491a hand/8491b
#8463 | change in a task lost (#8520) | prog/8463_0 prog/8463_1 prog/8463_2
#8452 | cast of a parsed object keeps old values (#8467 #8526) | hand/8452b hand/8452c hand/8452d prog/8452
#7966 | wrong type read through a view passes the catch (#8549) | prog/7966_0
#7845 | REGRESSION: a generator with a regular expression is refused, 0.6.0 took it | multi/7845 prog/7845_0
#7821 | change after the store in Mutex.with lost | hand3/7821b hand3/7821c prog/7821_0
#7820 | write in Mutex.with lost | hand/7820b prog/7820_0
#7754 | Map or Set changed after spawn: old value, no word (first point; the rest may wait) | hand/7754b hand/7754c hand/7754d hand2/775
#7716 | an observer as an object literal is never given back: 1500/0 blocks in 300 rounds; 0.6.0 too | prog/7716_0 prog/7716_1 prog/7716_2
#7658 | velt/jsx: a spread without the optional key takes an earlier attribute away; the second point is right now | hand3/7658a prog/7658_0 prog/7658_1
#7616 | Object.values(null), for-of of no list end the program in a try; Object.keys is right now | hand/7616b prog/7616_0
#7577 | REGRESSION: a debug build stops (134), 0.6.0 ran it | hand2/7577r prog/7577_0 prog/7577_1
#7572 | REGRESSION: exit 139, 0.6.0 prints 9 | hand2/7572b hand2/7572c hand2/7572r prog/7
#7511 | for-in over a null any ends the program; small | hand3/7511b prog/7511_0
#7472 | REGRESSION: internal error of the compiler, 0.6.0 ran it | hand2/7472r prog/7472_0
#7452 | error of a called function passes the catch (repeat, toFixed, toISOString, xs[i].n) | hand/7452_anyrepeat hand/7452_arr hand/745
#7378 | REGRESSION: refused, 0.6.0 ran it | hand2/7378r prog/7378_0
#7103 | r["a"].b of a record in a try ends the program | hand/7103b prog/7103_0

## NICE
#8541 | #8542 | prog/8541_0
#8530 | #8535 | -
#8525 | goes with #7452 | prog/8525_0
#8511 | #8522 is ready | prog/8511_0
#8496 | the refusal may go once Object.assign copies every key | prog/8496_0
#8398 | infer on an optional field with null | hand/8398b prog/8398_0
#8381 | the struct with NaN as a key: 0.6.0 found it, main does not | prog/8381_0
#8141 | two computed keys of one name | prog/8141_0
#8116 | OneArg: 0.6.0 took it, main refuses; the third point is right now | hand2/8116b hand2/8116c prog/8116_0 prog/8
#7949 | report of an uncaught error lacks its fields | prog/7949_0
#7834 | toEqual of URL, URLSearchParams | hand/7834
#7805 | brackets in the text of a type | hand2/7805b prog/7805_0 prog/7805_1
#7782 | [cause] left out when the options are data | prog/7782_0
#7762 | report of an uncaught error lacks its cause | prog/7762_0
#7738 | #7741 is ready | prog/7738_0
#7671 | an error in a package is shown as an internal one | multi/7671 prog/7671_0
#7649 | a stale offer lets a program through | multi/7649
#7629 | second error after a failed throw operand | prog/7629_0 prog/7629_1
#7628 | typeof of a thrown text kept in a list is object | hand/7628c multi/7628
#7521 | main() without a main: ends with 139, should be an error | hand/7521
#7496 | report of a listener error lacks its place | prog/7496_0
#7443 | console.log format in a generic function | prog/7443_0
#7247 | an override with another default and | null gets the base default | prog/7247_0
#7198 | no completions after name. (still 0 items) | prog/7198_0 prog/7198_1

## DONE
#8421 | `Object.create(null)` in generated code and `{ ["__proto__"]: 1 }` are refused | prog/8421_0 multi/8421
#8402 | By units: tests/golden/lang/errors/getter_returns_method.velt | VELT_UNITS=1
#7986 | By units, passes now: tests/golden/lang/object_view_refused_getter.velt | VELT_UNITS=1
#7982 | nightly: the database packages fail | nightly run
#7895 | sema: a closure in a field called `cause` is taken for one that crosses to ano | prog/7895_0
#7807 | An error of a proxy's defineProperty trap passes over the catch around Object. | prog/7807_0
#7798 | main fails on macOS | ci run
#7797 | main fails on Windows | ci run
#7791 | By units: tests/golden/lang/any_collection_override_throws.velt | VELT_UNITS=1
#7761 | An object whose callback captures it is never given back when no other variabl | prog/7761_0 hand4/7761b
#7731 | A type parameter inferred from a callback is refused where the variable's type | prog/7731_0 hand2/7731b
#7707 | A refused delete through any (a fixed property, a class field) ends the progra | prog/7707_0 hand2/7707b
#7634 | A record with named members is taken for an object without fields by what look | hand/7634a hand/7634b hand/7634c hand/7634
#7590 | A literal with a plain boolean stops where it is read at a type with boolean | | prog/7590_0 hand4/7590b
#7580 | sema: an operation on an any is taken to throw what every proxy trap throws, n | prog/7580_0 hand4/7580b
#7576 | A refused view is a silent copy once the program reads a member of any `any`:  | prog/7576_0
#7560 | By units: tests/golden/lang/part_replaced_to_json_inner.velt | VELT_UNITS=2
#7559 | By units: tests/golden/lang/object_view_refused_class_throws.velt | VELT_UNITS=2
#7537 | main fails on macOS | ci run
#7422 | A generic spread returned as `any` lists its keys in the declared order | prog/7422_0
#7419 | ICE: a generic function that throws E | V, where V may be undefined or null | prog/7419_0 hand4/7419b
#7280 | A Map subclass whose get may throw: errors inside std in every program with Sy | prog/7280_0 hand4/7280b
#7267 | ICE: .catch((e: unknown) => …) on the promise of a function that throws two ki | prog/7267_0 hand4/7267b
#7147 | installOnWorkers: a module variable that reaches itself ends the program, and  | prog/7147_0 hand/7147b hand4/7147c
#7119 | By units: tests/golden/lang/range_error_caught.velt | VELT_UNITS=2
#7118 | By units: tests/golden/lang/json_own_tojson_throws.velt | VELT_UNITS=2
#7116 | By units: tests/golden/std/json_own_tojson_throws_to_caller.velt | VELT_UNITS=2
#7115 | By units: tests/golden/lang/json_own_tojson_getter.velt | VELT_UNITS=2
#7114 | By units: tests/golden/lang/json_own_tojson.velt | VELT_UNITS=2
#7113 | By units: tests/golden/lang/generator_iterator_helpers.velt | VELT_UNITS=2
#7112 | By units: tests/golden/lang/range_error_wider_catch.velt | VELT_UNITS=2
#7111 | By units: tests/golden/lang/range_error_shapes.velt | VELT_UNITS=2
#7110 | By units: tests/golden/lang/json_to_json_member.velt | VELT_UNITS=2
#7072 | The TypeError of a converted function's call is not caught: the program ends | prog/7072_0 hand/7072b
#7057 | main fails on Windows | ci run
#7014 | sema: `static override` is refused | prog/7014_0

## NIGHTLY
#7669 | main fails on Linux | nightly run 53275973787 on 879e1d9e8b
#7549 | nightly benchmarks regressed | nightly run 53275973787 on 879e1d9e8b

## PLAN

## LATER
#8545 | declare class in a module | hand/8545b prog/8545_0
#8544 | A () => void given where () => void | Promise<void> is expected allocates a wr | prog/8544_0
#8543 | Code in a read asks whose an object is also where no reader makes one of its c | -
#8529 | A server at part load: fewer workers awake, less processor time for each messa | -
#8523 | A for-of over a list told out of a union is refused where its body assigns the | prog/8523_0
#8519 | Readers of an RwLock take turns where a literal anywhere makes a record of the | -
#8513 | The search for reference cycles pauses a program with a large graph of objects | -
#8494 | http-server: what a waiting connection still holds (5.4 KB), and one timer for | -
#8489 | An interface at another type whose member gives an object of T: the check says | hand/8489a
#8486 | A not enumerable property defined on a parsed object is lost without a word | prog/8486_0
#8470 | Run speed: a made function is called directly only where its maker and what it | prog/8470_0
#8464 | A cycle through a promise is never given back | prog/8464_0
#8461 | Two function declarations that name each other as values are other values to e | hand3/8461b prog/8461_0
#8451 | An inherited name read through an `any` gives an error where Node gives a valu | hand/8451a hand/8451b
#8443 | `o[key]?.()` of a stored method that uses `this` keeps the object it was read from | prog/8443_0
#8440 | sema: an object held as an any and given as a type with an instance of a class | prog/8440_0
#8437 | Keys through `any`: what still differs from Node beside #8399 [two of six points right now] | hand/8437f hand/8437g prog/8437_0 prog/843
#8433 | velt dev: the first use of async in a program is checked whole | -
#8428 | sema: an inner arrow's parameter takes its type through an async callback, the | hand/8428a hand/8428b hand/8428c prog/8428
#8426 | std: a line printed before an await of a due timer is never written when the n | prog/8426_0
#8416 | `false | true` from a conditional type is not `boolean` as an argument of a ty | prog/8416_0
#8410 | JSON.stringify of an object converted from any ends the program when an own ge | prog/8410_0
#8407 | velt build --js: smaller files, a dependency's define, a runtime that gives on | -
#8403 | for...of over a list whose items are a union with a struct takes heap blocks f | prog/8403_0
#8401 | JSX on a server: a bare attribute is written without asking the library | -
#8400 | A tuple or array of type parameters isn't a readonly array of what they extend | prog/8400_0
#8378 | for...in of an object cast from JSON.parse visits a key deleted during the loo | hand/8378b prog/8378_0
#8372 | URL: hosts with letters outside ASCII (IDN) are refused: http://bücher.example | prog/8372_0
#8368 | check: a class that only looks like a cast's type makes the whole check run ag | prog/8368_0
#8361 | By std's unit, a generic method named as one std calls through any is said to  | prog/8361_0
#8360 | JSON of a union, a Map or a base class in a method called through any stops the program [an internal error when it runs; 0.6.0 too] | hand2/8360b hand2/8360c hand3/8360x hand3/
#8356 | Response.error() and redirect() headers are immutable in Node; signatures that | -
#8337 | A conditional type that names itself is refused: type Params<P> = P extends …  | hand/8337b prog/8337_0
#8336 | A type parameter in a mapped type over its keys is inferred as Error: combineR | prog/8336_0 prog/8336_1
#8316 | A function cast out of an any to a generic type loses arguments when widened t | prog/8316_0 prog/8316_1 prog/8316_2
#8295 | std: String.prototype.normalize is missing | hand/8295
#8282 | Object.freeze of a value cast from `any` does nothing once the program writes to another such object [first program right now; for-in of JSON.parse(..) as P still 1 again | hand/8282b hand2/8282c hand2/8282d hand2/8
#8270 | Scheduler: a wait with a time limit ties its task to its worker for good | -
#8257 | std's generators: a type's kind as a number, not compared as text | -
#8244 | Rename in the editor: what is still refused, after 0.7.0 | -
#8233 | std: the hash of a compound Map key depends on the number of its map | -
#8226 | A bitwise expression of literals as an index is computed in 64 bits | prog/8226_0 prog/8226_1
#8209 | Loops over lists by index: safe code is 1.6 times as slow as addresses in a nu | -
#8200 | web: compile a module while it is loaded (compileStreaming) | -
#8196 | package.velt: files of an app that go into the build's folder | prog/8196_0
#8194 | wasm: smaller modules for UI programs (any's operations by a table, function n | -
#8171 | A WebAssembly build is not the same twice: the module is named after the linke | -
#8160 | perf: a cheaper write through any inside a function handed to one that catches | -
#8159 | Renaming an exported name in the editor leaves the files that import it as the | prog/8159_0 prog/8159_1
#8132 | A loop over tuples takes half as many instructions again while one tuple view  | prog/8132_0
#8127 | WebAssembly threads: a printed line is missing before a trap in WebKit, and No | -
#8124 | A workspace's file named through a symbolic link doesn't build: "install-….json is not up to date" [right on Linux, as is 0.6.0; needs a Mac] | multi/8124
#8117 | sema: check says nothing about a changing closure that reaches another task th | hand/8117b hand2/8117c prog/8117_0
#8114 | perf: a cheaper error check for calls through an interface where only one clas | prog/8114_0
#8112 | std: JSON.stringify differs from Node for a root toJSON that gives undefined a | hand/8112a hand/8112b
#8111 | native: two inputs of a kept C library that are in no key | -
#8084 | Writes and casts through any: six differences from Node [five points right now] | hand/8084n prog/8084_0 prog/8084_1 prog/80
#8079 | A field added through a cast to an object of a std class (Event, Map, URL, Blob) is lost at the next cast [the two points at the end: the second is right, structuredClone | hand2/8079b hand4/8079c prog/8079_0
#8073 | A write through an any makes a view where nothing could tell a copy (twice the | prog/8073_0
#8072 | opt: how sort is specialized for its comparison depends on the order const_fie | -
#8071 | sema: where function types and methods extend otherwise than in TypeScript [1 and 3 right now] | hand/8071a hand/8071b hand/8071c prog/8071
#8059 | An object made from a literal under a lock is refused as one of any class, onc | prog/8059_0
#8046 | The text of a proxy with a get trap, and await of an object with a then, end the program past a catch [caught now, text still not [object Object]] | hand/8046c prog/8046_0 prog/8046_1
#8042 | A literal's method called on an object of another literal stops with a TypeErr | prog/8042_0
#8023 | velt dev: after a handed-over restart std's prebuilt library is never linked a | -
#8013 | velt/path knows no drives: on Windows isAbsolute("C:\\a") is false, and there  | hand/8013 prog/8013_0
#7994 | native: a package from a path or git uses its own prebuilt library while its n | -
#7993 | check: an accessor or a Proxy trap that changes a captured variable is sent to | hand/7993b prog/7993_0
#7956 | any: an error thrown by a function written to an object literal's method passes the catch; a literal's method moved to another object stops [first right now] | hand2/7956b prog/7956_0 prog/7956_1
#7952 | A package with a `protected` member is checked with all of the standard librar | -
#7937 | An error from an element of an any's array read as a typed array isn't caught by the calling function [second program right now (#8022)] | prog/7937_0 prog/7937_1
#7935 | A typed array over a Proxy: the traps see an extra read of length, and sort sk | prog/7935_0
#7931 | An unused constant stays in the program when its maker fills in a default valu | prog/7931_0
#7892 | A union object keeps its old tag where the tag is written through an any: fields typed any, accessors, JSON.parse objects, Record<string, any> [only the third left] | hand/78921 hand/78922 hand/78923 prog/7892
#7873 | vir: an unused union of a class and its subclass can reverse a generic call's tags [both programs right, tags not looked at] | prog/7873_0 prog/7873_1
#7862 | sema: a test with `in` leaves the whole union on a field | prog/7862_0
#7851 | Object.keys, a spread and a write of a union whose members differ in accessors | prog/7851_0
#7840 | A program is accepted or refused depending on the order of its functions (circ | hand/7840b prog/7840_0 prog/7840_1
#7831 | vir: a `catch` that throws its error on counts as always throwing | prog/7831_0
#7819 | The first check after an install hashes every std file again | -
#7818 | sema: C[K] with a concrete C and a generic K extends keyof C is refused | prog/7818_0
#7816 | No unknown regressions between releases: a fixed bar, a fixed set of programs, | -
#7813 | stress: the http program's connections are sometimes reset on a busy Mac | -
#7811 | units: a check without error-set variables gives three Proxy programs other co | -
#7801 | Blocks not given back after a caught panic at a Promise.all of different types [10416/7613 blocks] | prog/7801_0
#7796 | Windows: velt clean --cache and replacing the toolchain are refused while a un | -
#7794 | A listener without a parameter through any panics; PriorityQueue's comparator  | hand/7794b prog/7794_0 prog/7794_1 prog/77
#7792 | units: the self-check of the live walk finds the CPU check of std too much in  | -
#7790 | std/net on Windows: a burst of connections stood still once, and one connectio | -
#7789 | A build from std's unit reads 1,600 std functions only to put stubs in their p | -
#7786 | A change of std's own state through an any inside a mutex's callback isn't ref | prog/7786_0
#7781 | A refused write or delete of a record's read-only property ends the program in | prog/7781_0 prog/7781_1
#7775 | Release builds: a short early return pays for the registers of the function's  | prog/7775_0 prog/7775_1
#7774 | std: spread.test.velt 'draws another for strings' can fail by the secret drawn | -
#7772 | http-server: on Windows a client that is still sending can miss the last answe | -
#7771 | A very long sum stops the compiler with a stack overflow (main takes fewer terms than 0.6.0) [9,500 terms check; see #7778] | hand/7771
#7768 | sema: a small function of std joins all values given to it in the check of wha | -
#7767 | regex: a quantified group that can match nothing ends before Node's match does | prog/7767_0
#7766 | velt cache warm: compile std's prebuilt hook objects side by side | -
#7753 | Two builds of one program differ on macOS and Windows: the linker's temporary  | -
#7752 | velt cache warm: a small program's first build finds fewer of its functions th | -
#7750 | A manifest changed during a build's resolve may be stamped against the earlier | -
#7745 | undefined as a conditional type that is null for this type argument gives null | prog/7745_0
#7744 | A benchmark runs half the instructions when an unrelated function is added (lo | -
#7742 | velt_opt: whole numbers are multiplied as integers where every result goes bac | -
#7740 | Cranelift: whether a hot loop's length stays in a register depends on unrelate | -
#7739 | A Map, an array or an object that holds itself through an `unknown` is never given back [map and object are given back now, the array 300/0] | prog/7739_0 prog/7739_1 prog/7739_2
#7736 | spawn of a synchronous function works on a copy when another spawn in the prog | prog/7736_0
#7734 | A closure two tasks would change isn't reported while its maker is done with a | prog/7734_0
#7730 | In a program with a Proxy, a host element's spread loses the keys an object fr | prog/7730_0
#7710 | A captured object that a handler takes out of a caught error and changes: the  | prog/7710_0
#7708 | Run speed: one Proxy in a program slows the fields and arrays of every class c | prog/7708_0
#7702 | A refused number of an array or tuple ends the program when a called function, console.log or JSON.stringify reads it, though a catch is around it [JSON.stringify caught  | hand2/7702b hand2/7702c prog/7702_0
#7698 | Program size: glue made once per type carries an error's way out in every copy | -
#7697 | Program size on Linux: equal functions are kept once per type, about 10 % of a | -
#7696 | Run speed: one array cast out of an any slows every array of that element type | prog/7696_0
#7691 | Release builds: an inlined loop keeps a value on the stack and rebuilds consta | prog/7691_0 prog/7691_1 prog/7691_2
#7689 | The order of a generic union's members depends on what else the program holds | -
#7686 | A `for...of` over a field is refused once a subclass overrides a method called | prog/7686_0
#7684 | velt lsp: the first answer waits for the check of the whole workspace | -
#7682 | Interfaces met by a std class's own members, and a Map field compared before i | hand/7682d hand/7682e prog/7682_0 prog/768
#7672 | sema: `switch (true)` narrows by its cases, as `if` does (TypeScript 5.3) | prog/7672_0
#7661 | Results of throwing functions in registers: a value and its error still come b | -
#7659 | A proxy made by a generic function: a trap that spreads its typed target loses | hand/7659 prog/7659_0
#7657 | formData() of a damaged multipart body: an Error where Node throws a TypeError [TypeError now; the boundary in a line is to be documented] | prog/7657_0
#7654 | A regular expression literal in a function is compiled anew each time it is re | prog/7654_0
#7648 | A function with properties inside an object that is cast to another type: writ | prog/7648_0
#7646 | An object literal with accessors cast to an interface of other types: a write misses its setter, and in a generic function the cast stops [first right now, the generic ca | prog/7646_0 prog/7646_1
#7644 | A with callback that only reads an any waits for the module lock in programs t | hand/7644
#7641 | Texts of a tuple with a symbol and of a list with a null-prototype record, and the tag of a union that views a Proxy [third right now] | prog/7641_0 prog/7641_1 prog/7641_2
#7640 | A lock callback still reaches module state unseen through a Proxy, Reflect.set | prog/7640_0
#7632 | A server render of 100 nested components overflows the 8 MB stack in a release | prog/7632_0
#7626 | packages: compressed archives for publish and install | -
#7624 | (E | A)[] and { v: E | A } are refused where E is never and A may be undefined | prog/7624_0
#7621 | A union value made through any keeps an old tag: a getter that throws later, an object in a field, a Proxy with a get trap [only the object in a field left] | hand/7621a hand/7621b hand/7621c hand/7621
#7612 | vir: more literals and rest arguments that need no heap block | -
#7610 | std: a refused delete through a Record view of an object with a defined proper | hand/7610b prog/7610_0
#7596 | delete of an optional field of a class: the field can not be absent | hand/7596b prog/7596_0
#7595 | The keys() iterator of a Map of locks is refused as a value | prog/7595_0
#7594 | An interface value holding a Mutex is printed through a generic function witho | prog/7594_0
#7591 | vir, sema: an object converted through a generic object type loses the keys its type lacks, by the order types are met in [only the last program left] | hand/7591b hand/7591c prog/7591_0 prog/759
#7589 | A write to a parsed object by a run-time key is not seen through a cast of it | prog/7589_0
#7586 | velt check and velt run disagree on a function stored in a literal: std's own  | prog/7586_0 prog/7586_1
#7585 | A write through a cast of an event's detail is lost, and a key added to an obj | prog/7585_0 prog/7585_1
#7582 | An arrow in a class field given to spawn changes a copy of its object, without | hand/7582b prog/7582_0
#7581 | ICE: JSON.stringify called only by code a generator wrote, behind an interface method [internal error when it runs] | multi/7581
#7579 | A write to an object given as any is lost where the type has an optional field | prog/7579_0
#7573 | sema: a change after a spawn isn't reported where the task calls a function by its name [by name it is told now, through a field not] | hand2/7573b prog/7573_0
#7568 | vir: a cheaper write of an object into a field through an any | prog/7568_0
#7563 | ICE: a generic function that writes a field of its bound, given an object literal with a getter [internal error, 0.6.0 too] | prog/7563_0
#7558 | By units: tests/golden/std/iterable_print_beside_response.velt [passes with VELT_UNITS=2, in one context (VELT_UNITS=1) still refused to print] | -
#7556 | A store through an element of an array type from `any` evaluates the array aft | prog/7556_0
#7554 | Importing velt/ops makes a vector's / throw BigInt's RangeError | prog/7554_0
#7547 | A returned object that nothing else holds is refused as a copy [refused, 0.6.0 too] | prog/7547_0
#7546 | Writes of a frozen object that go through: by a key in generic code, and after | hand/7546c prog/7546_0 prog/7546_1
#7545 | The text of a record passes over a Symbol.toStringTag given in its literal or  | prog/7545_0 prog/7545_1
#7544 | The text of a value in a union or of a type parameter passes over its Symbol.t | prog/7544_0
#7543 | A method called through any on a trapless proxy of a Map, Set, WeakMap or Weak | prog/7543_0
#7531 | A class method called through `any` with an object literal stops with a TypeEr | prog/7531_0
#7530 | JSON.stringify writes a function held as a Record as an object with its proper | prog/7530_0
#7520 | A panic caught from a spawned call of a function value leaves a block allocated [380/338 blocks] | prog/7520_0
#7515 | Cranelift: one u8[] in an any makes every write and fill of a u8[] in the program twice as dear | prog/7515_0
#7509 | An object held as an interface and cast through any to an object type is a cop | prog/7509_0
#7505 | Programs refused only where a signature asks for a function's result: thrown t | hand/7505a
#7498 | A frozen object typed as an interface with a readonly array field can be written [only isFrozen of a Record left] | hand2/7498b prog/7498_0
#7490 | A method taken off an any and called with .call(object) leaks the object [61/51 blocks] | prog/7490_0
#7484 | A field read on a `shared<T>` that can't be read like its `T` says "no field"  | prog/7484_0 prog/7484_1
#7481 | A loop over a generator whose `finally` calls a function kept in a field is bu | prog/7481_0
#7477 | A small cycle of objects with function fields costs a thousand steps when it i | prog/7477_0
#7474 | Release: a long function keeps a stack slot for every temporary (no lifetime m | -
#7466 | A loop over Object.entries allocates each pair in a program that casts an any  | prog/7466_0
#7463 | A trapless Proxy of a Date held as `any` answers for the date where Node throw | prog/7463_0
#7441 | A lock's callback that only adds pays for the search for cycles | prog/7441_0 prog/7441_1
#7437 | sema: no test tells whether the rule for record copies that live during a call | -
#7432 | velt dev: after a hot swap, tell the program which files' text it was built fr | prog/7432_0
#7421 | `velt check` crashes ("ICE: adt") on a generic function that returns one of two spreads, first met in an overload [internal error, 0.6.0 too] | prog/7421_0
#7407 | A weak table whose value holds its key: freeing one such object costs 13,400 i | -
#7396 | c_struct_varargs hung once on Windows arm64, cause unknown | -
#7390 | velt dev: VELT_DEV_VERIFY says a warm version isn't the cold one: the allocato | prog/7390_0 prog/7390_1 prog/7390_2 prog/7
#7384 | 0.7.0: silent wrong results, third list [open of its list: #7498 and #7530, both LATER] | -
#7376 | sema: changes a worker's copy misses that the check for installed handlers doesn't see (#5224) [alias told now] | hand/7376a hand/7376b prog/7376_0
#7374 | A promise cast to Promise<unknown> in the argument of spawn is refused as a mo | hand/7374b prog/7374_0 prog/7374_1
#7369 | A class field without a type takes no narrowed type from filter or find with a | prog/7369_0
#7367 | Object.defineProperty with only a value on an absent optional field leaves it  | prog/7367_0
#7359 | `v.constructor` of an any makes the objects of all kinds of values at each cal | hand2/7359x prog/7359_0
#7350 | A rest pattern of a value cast to a generic type loses the object's extra keys | prog/7350_0
#7349 | A field with a mapped type over a type parameter: not found through an alias,  | prog/7349_0 prog/7349_1
#7344 | debug: a loop over a Map's entries costs 130 instructions more for each once a | prog/7344_0
#7342 | A generic cast that copies a class's object can be told from it: Object.isFroz | hand/7342b prog/7342_0 prog/7342_1
#7335 | An element an array can't hold, written through a view of it, ends the program | prog/7335_0
#7323 | A debug build of a small server is 28 KB larger on Windows with std's prebuilt | -
#7299 | Reads and writes through a view of a record cost about 1,700 instructions | -
#7286 | Generated instances named by what they are, not by the round that asked for th | -
#7281 | any cast to an instance of a generic interface at any: a TypeError where Node  | prog/7281_0
#7271 | Some programs compile differently with and without error set variables | -
#7270 | units: packages checked over std's unit, as a unit of their own | -
#7268 | ICE: a class with a Mutex as a value of an interface of fields alone, in a program with a Proxy ("Mutex<T> must be a struct") [internal error, 0.6.0 too] | prog/7268_0
#7266 | velt dev: a value whose initializer starts a timer deep in recursion stays old | prog/7266_0
#7259 | A rest pattern of a proxy reads the names it leaves out a second time | prog/7259_0
#7256 | Cycles through closures: a cheaper way (build of classes with handlers, runnin | -
#7255 | A release program just below ONE_UNIT_BELOW takes twice as long to build as on | -
#7254 | @gpu: five ordinary forms still print more than one writes by hand | prog/7254_0 prog/7254_1 prog/7254_2 prog/7
#7234 | A const that reads a tested field or element ends the program where the place got another type, another literal, or a yield came between [only the fifth left] | hand/7234e hand/7234x0 hand/7234x1 hand/72
#7229 | velt/gpu: vectors of u32 (vec2u, vec3u, vec4u) | prog/7229_0
#7223 | A string compared with itself reads all its bytes: strEquals never looks at th | prog/7223_0
#7221 | An `unknown` const or parameter captured by a function is not narrowed by `typ | prog/7221_0
#7220 | Whether a std function reports its caller's line depends on the order of lower | -
#7209 | A debug build after an edit keeps counting types only the older version shared | prog/7209_0
#7197 | A clone() that writes a module variable while a worker's copy is made changes  | prog/7197_0
#7196 | A third of a large application's functions are the ones made for each type tha | -
#7176 | vir: a debug build that starts from the last one's counted types can count one | prog/7176_0
#7168 | Lowering passes that skip unchanged functions: what recording costs and what i | -
#7160 | Import a file's text: import x from "./file" with { type: "text" } | -
#7159 | spawn: a copied environment costs a map lookup where it can't lead back to its | -
#7146 | Check time grows with every way to a promise in wide types stored as one anoth | prog/7146_0
#7132 | Writing an element of a proxied array without a `set` trap runs its `get` trap | prog/7132_0
#7122 | build cache: a program that calls process.exit prints no VELT_RC_STATS counts  | -
#7117 | By units: tests/golden/lang/any_catch_generic_generator.velt [passes with VELT_UNITS=2, in one context the build fails] | -
#7107 | A program can't say what happens on an unhandled rejection or an uncaught erro | -
#7097 | A write of a wider value through a view boxes it and finds the field by name | prog/7097_0
#7096 | An object literal of constants is made once where nobody can tell | prog/7096_0
#7066 | Build speed at the root: each function checked, lowered and compiled once | -
#7060 | velt doc: look up one module, name or package of the installed version in the  | -
#7059 | gpu: tests for `@gpu` functions: compare processor and card, run without a car | -
#7048 | TS compat: built-ins Velt lacks (console.dir/time/count, process.platform/upti | hand/7048a hand/7048b hand/7048c hand/7048
#7044 | velt publish: a license field, a note when no license file is there, and --dry | -
#7042 | Typed uses of a class ask for a proxy everywhere once an any is narrowed to it | -
#7035 | A variable a type guard narrowed is converted at each read: convert it once | prog/7035_0
#7031 | TS compat: type names of lib.d.ts that Velt doesn't know (RegExpExecArray, ArrayLike, PromiseSettledResult<T>, …) [the names tried compile; a few left] | hand/7031b hand/7031c hand/7031d hand2/703
#7029 | JSON.stringify with a replacer: a proxy inside the value is listed in another  | prog/7029_0
#7024 | Ready-built libraries built on Windows differ in a few bytes from those built  | -
#7022 | A proxy of a Map or a Set held as any: an array pattern still walks it, and a trap that gives an array's iterator is not walked [first right now] | prog/7022_0 prog/7022_1
#7009 | An any given to a type and written: make the second check and the write cheape | -
