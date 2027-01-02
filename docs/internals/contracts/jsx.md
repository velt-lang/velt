# JSX provider contract

How the compiler lowers TSX and what a **provider** (`std/jsx`, sigx, any SSR renderer) must
export. Design and rationale: [docs/internals/design/tsx.md](../design/tsx.md). Nothing here is
specific to one framework; providers live in their own packages.

## Choosing the provider
The import source of a file is, in order:
1. a `/** @jsxImportSource <source> */` pragma among the file's leading comments (the comments
   before the first token). Velt also reads it from a line comment (`// @jsxImportSource
   <source>`), but `tsc` reads it only from a block comment, so a file shared with a TypeScript
   client uses the block form (`velt check --ts-compat` reports the line form);
2. `jsx: { importSource: "<source>" }` in the package's `package.velt`
   ([manifest.md](manifest.md) "JSX import source");
3. `std/jsx`.

What the runtime exports chooses how its JSX compiles ("Automatic runtimes" below); everything
else here is the provider contract, which a runtime with `jsxComponent` has.

A module that contains JSX implicitly imports `<source>/jsx-runtime` (a package path like
`sigx/jsx-runtime` or `std/jsx/jsx-runtime`). Its exports are visible in types as the namespace
`JSX` (`JSX.Element`, `JSX.IntrinsicElements`, …) in that module, exactly as if the file had
`import * as JSX from "<source>/jsx-runtime"`; the factory functions are called by generated
code only. The import runs the runtime module, before the file's own imports, as `tsc` writes it
above them. A file that never uses JSX does not load the runtime. A relative pragma source
(`./ui`) is relative to the file; a relative `importSource` in package.velt to the package root.
A name `JSX` the module declares or imports itself wins over the implicit namespace.

JSX is allowed in `.velt` and `.tsx` modules; in a `.ts` module it is a loader error ("JSX is not
allowed in a `.ts` file", at the first element, with a note to rename the file to `.tsx`;
`crates/velt_loader/src/jsx.rs`), as in TypeScript. The provider is chosen the same way for every
kind of file.

## Why this differs from TypeScript's `react-jsx` runtime
TS calls one `jsx(type, props, key)` for both tags and components and lets the runtime iterate
`props`. Velt has no runtime reflection over object fields (objects have
compile-time shapes), so the compiler does the part TS leaves to the runtime:
- intrinsic tags get their attributes as a **name list + value list** (names are constants);
- components are passed to `jsxComponent` / `jsxAsyncComponent` **uncalled**, with their props
  and a compile-time name, exactly like TS's `jsx(Card, props)`: the provider decides when and
  around what a component runs (parent-first rendering, `provide`/`inject`-style context,
  client-only islands, error boundaries), so components shared with a TS client behave the same
  on the server;
- there is no `jsxs`: children are always passed as an array, so the static/dynamic child
  distinction TS uses for key warnings carries no information here.

## Automatic runtimes (TypeScript's `react-jsx`)
A runtime is chosen one way (`jsxImportSource`), and what it exports decides how its JSX compiles.
One function (`crates/velt_sema/src/body/expr/jsx/provider.rs`, `lowering_of`) decides between
two lowerings ([#2314](https://github.com/velt-lang/velt/issues/2314) discusses others): a runtime
that exports `jsxComponent` has the provider contract below, and one that exports `jsx` or `jsxs`
needing at most `type`, `props` and `key` is TypeScript's automatic runtime, as React's, Vue's,
Preact's, Hono's and sigx's are: `tsc` with `"jsx": "react-jsx"` compiles against it unchanged, and
so does Velt. `jsxDEV` is for `react-jsxdev` and is not read. A runtime that also exports
`jsxTemplate`, `jsxEscape`, `jsxAttr` and `jsxSoleChild` (sigx) gets its host elements compiled
into template strings ("SSR precompile of an automatic runtime" below); without all four, every
element is one call, as `tsc` emits it (`crates/velt_sema/src/body/expr/jsx/automatic.rs`):

```ts ignore
<box a={x}>c</box>     // jsx("box", { a: x, children: c }, key)
<Card a={x} />         // jsx(Card, { a: x }, key): the component as it is
<>c</>                 // jsx(Fragment, { children: c }, key)
<box>{a}{b}</box>      // jsxs("box", { children: [a, b] }, key)
<box>{...xs}</box>     // jsxs("box", { children: [...xs] }, key)
```
- **Exports.** Only what a module's JSX uses must be there: `jsxs` for an element with two or more
  children or a spread child, `jsx` for the others, and `Fragment` for a fragment. A factory is a
  function or a constant holding one (`export const jsx = (…) => …`), with parameters `type`,
  `props`, `key` (a runtime may leave out `key`: one it does not take is evaluated and dropped) and
  further optional ones, which get `undefined`. A rest parameter gets what follows: `jsx(type,
  props, ...rest)` has the key as `rest[0]`, or an empty `rest`. `Fragment` is a value
  (`Symbol.for("sigx.Fragment")`) or a function, a generic one at `unknown`. A factory must have a
  function type: `tsc` does not check these calls and takes `export const jsx: any`, but the
  compiler calls the factory with what each element gives, so that is refused, with a message.
- **The `props` parameter** is a `Record<string, V>`, an index signature (`{ children?: JSXChildren;
  [key: string]: any }`, also with `| null`), `any`, `object`, `unknown` or a type parameter. A
  named object type without an index signature is refused, with a message: the props hold whatever
  the element was given, spread fields included, and a Velt object has a fixed shape, so such a call
  could not hold them.
- **Types.** `JSX.Element`, `JSX.ElementType`, `JSX.IntrinsicElements`, `JSX.IntrinsicAttributes`
  and `JSX.ElementChildrenAttribute`, as `tsc` finds them: a `namespace JSX` the runtime exports is
  the only one read. Without one, a `declare global { namespace JSX { … } }` of any module of the
  program; declarations of `IntrinsicElements` and `IntrinsicAttributes` in several modules all
  count, for the JSX itself (two renderers, or a user's own tags). A type path written in a program,
  `JSX.IntrinsicElements`, names one declaration: its module's, else the first. The runtime's flat
  exports (`Element`, …) are read too, after its namespace, for Velt's own runtimes. A module that
  declares or imports a namespace `N` itself does not see a global `N` (TS2694). Without
  `JSX.Element`, an element has the factory's result type. `JSX.IntrinsicElements` is needed at the
  first intrinsic element (TS7026).
- **Checking** is `tsc`'s: intrinsic attributes against `JSX.IntrinsicElements[tag]` (an index
  signature gives every tag), component attributes against the component's props and
  `JSX.IntrinsicAttributes` (missing and unknown props, contextual types of arrow functions, generic
  components); children against the field `JSX.ElementChildrenAttribute` names. A component may be a
  function with properties (sigx's `component(…)`): its call signature gives the props, and an
  intersection with an interface without members (`P & ComponentAttributeExtensions`) is `P`. It may
  take more than its props (Vue's `(props, ctx)`). Its result must be a `JSX.Element` or `null`
  (TS2786), unless `JSX.ElementType` is declared, which the compiler does not read further. The type
  arguments inferred from the props must meet the constraints. Props of type `any` or of a union are
  not checked field by field; a `Record`'s values are checked against its value type. A tag of type
  `any`, `string` or a union with `string` takes any props, and a tag of one string literal type is
  that intrinsic element. Tags with `-` or `:` are declared like others (TS2339); of attributes,
  only an undeclared one with `-` is unchecked. As in `tsc`, a later attribute replacing a spread
  field is the one checked, and an attribute a later spread field always replaces is TS2783;
  `children` both as an attribute and in the body is TS2710 when `ElementChildrenAttribute` is
  declared. A spread child must be an array (TS2609), or an `any`, converted as `x as any[]` is.
- **Props object.** A new object per element, built in one function (`automatic_props.rs`,
  `element_props`): the attributes and spread sources in source order, then `children` (the key is
  always `children`, as `tsc` emits it; one child is the child itself, several or a spread child an
  array, none leaves the key out). A later name replaces an earlier one in its place. A spread
  source's fields are all copied, also ones the target does not declare and a `key`; an optional one
  only when present (as elsewhere, an optional field holding `undefined` counts as absent). A
  `Record` and an `any` are copied at run time. Values are evaluated in source order, and stored as
  written: a value that may be nothing keeps its `undefined` or `null`.
- **`key`** is not in the props: it is the third argument, as written, `undefined` without one, and
  checked against the `key` field of `JSX.IntrinsicAttributes` where one is declared. A number going
  to a `key` parameter that takes only a string is its decimal string, because the parameter's type
  is what the value must be here; `tsc` does not check this call and passes the number. For the same
  reason a written `null` going to a parameter that takes only `undefined` arrives as `undefined`.
- **A key after a spread** (`<box {...s} key="k" />`). `tsc` and esbuild lower this to
  `createElement` from the import source's root module, for the old semantics of a spread that holds
  a `key`. An import source need not have such a module, and it is not part of what a runtime is
  compiled against, so here it is `jsx("box", { ...s }, "k")`, with `"k"` evaluated in its place and
  any `key` a spread source held left out of the props. Two `key` attributes are TS17001.
- **The component** is passed as itself (no adapter), so its properties stay (sigx tells components
  by `__setup`), and a runtime that keeps it in an `any` may call it. A generic one is passed at
  the type arguments inferred from its props.
- A class component is not supported ([#943](https://github.com/velt-lang/velt/issues/943)).

The goldens `lang/jsx_automatic_runtime` (sigx's shape), `lang/jsx_react_shape`,
`lang/jsx_vue_shape`, `lang/jsx_hono_shape` (with Preact's and Hono's exports),
`lang/jsx_only_jsxs`, `lang/jsx_props_object`, `lang/jsx_generic_factory`, `lang/jsx_typed_factory`,
`lang/jsx_sigx_signatures` and `lang/jsx_tag_any` print what Node prints for the same program
through esbuild's automatic transform; `lang/errors/jsx_automatic_*` check the messages.

## Compatibility rule
A component written in the TS/Velt common subset ([tsx.md](../design/tsx.md), "Sharing components
with the client") must type-check and **behave identically** under `tsc` with the provider's TS
runtime and under `velt` with its Velt runtime: same props object, same children shape (one child →
the child, several → an array, none → field absent/`null`), same `key` handling, same evaluation
order (props first; the component runs when the provider calls it), the same output for booleans and
`null` (nothing, or the provider's placeholder: "Children" below). Anything the compiler cannot
match is a compile error, never a silent difference. Known gaps are listed at the end.

## Required exports of `<source>/jsx-runtime`
Types (any declaration kind that `import * as JSX` can name). `number` in the unions below is
TypeScript's; a Velt provider spells it with Velt's number types, usually `i64 | f64` (std/jsx's
`Child` is `Element | Element[] | string | i64 | f64 | bool | null`).

| Export | Meaning |
|---|---|
| `Element` | What every JSX expression evaluates to (usually a class). |
| `Child` | Union of what may appear as a child, e.g. `Element \| Element[] \| string \| number \| boolean \| null`. Each child expression is coerced to it. |
| `AttrValue` | Union of what an intrinsic attribute may hold, e.g. `string \| number \| boolean \| null`. A provider that serializes event handlers adds its own handler type here. |
| `IntrinsicElements` | Object type; each field is a lower-case tag name whose type is the object type of that tag's attributes (`{ class?: string; href?: string; … }`). A tag that isn't a field is an error. |
| `ElementChildrenAttribute` (optional) | Object type with one field; its name is the props field that receives component children. Default `children`. |

Functions:

```ts
// Intrinsic element: <a href={u} class="x">…</a>
function jsx(tag: string, names: string[], values: AttrValue[], children: Child[],
             key: string | null): Element;
// <>…</>
function Fragment(children: Child[], key: string | null): Element;
// <Card title={t}>…</Card> where Card: (props: P) => Element
//   → jsxComponent(Card, { title: t, children: … }, key, "src/card#Card")
function jsxComponent<P>(component: (props: P) => Element, props: P, key: string | null,
                         name: string): Element;
// The component's accepted return type is whatever the provider's parameter says (e.g.
// `(props: P) => Child` lets components return null, strings or arrays like React's ReactNode).
// <Posts /> where Posts: (props: P) => Promise<Element, E>
function jsxAsyncComponent<P, E>(component: (props: P) => Promise<Element, E>, props: P,
                                 key: string | null, name: string): Element;
```
- **Overloads, and props that are a union.** As in a call, the first signature of `Card` that takes the
  element is meant, and of a union the member its attributes make: by its literals (`kind="one"`), its names,
  then its values' types. The element is then checked against that one, so its arrow functions have
  its parameters' types, and `P` is the signature's props, or the whole union. Props spread from a value
  of the union are that value's (`crates/velt_sema/src/body/expr/jsx/choose.rs`). An automatic runtime is given the
  component itself, and such props aren't checked field by field (below).
- The listed parameter order is the contract; a provider may narrow types (e.g. a fixed `E`)
  and the call is then checked against its signature like any call.
- The compiler never calls a component itself, so evaluation order is TS's: the props object
  (including already-built child elements) is evaluated, and the component runs when the
  provider calls it. Within the element, as in TS's `jsx(C, { ... }, key)`, the attributes
  (props, spread sources, attributes of every component) are evaluated in source order, then
  the children, then the key; a key after a spread source is evaluated in its place, as TS's
  `createElement(C, { ...o, key })`. Where the call's own order differs (props are passed in
  field order), the compiler binds the values to temporaries first. A provider may call it at
  once (`std/jsx`, no context) or store it and call it while rendering parent-first (a provider
  with `provide`/`inject`).
- A component that `throw`s: its error type must be accepted by the provider's signature;
  `std/jsx` reports errors from rendering.
- A component named by its function is passed as an adapter closure `(props) => Card(props)`
  (`Card()` when it takes no props), because a function value borrows its argument while a
  component may take ownership of its props or be `async`. Where `Card` takes ownership, the
  adapter passes another reference to the props: their objects and elements, a pending async
  element included, are shared, not copied. Any other function value is passed as it is
  (`crates/velt_sema/src/body/expr/jsx/component_call.rs`).
- **A second parameter.** When `jsxComponent`'s `component` takes two parameters, `component: (props: P,
  out: Out) => R`, a component may take the second one too, as that type or one it is assignable to
  (a class it extends): what the provider calls it with beside its props, whatever that is. One that
  takes only its props goes on as it is; one whose second parameter is another type is refused (TS2786).
  With a type parameter `R` for the result, the provider takes components that return nothing as well.
- `jsxAsyncComponent` is only needed by providers that support async components; without it,
  an async component is an error ("the JSX provider '<source>' does not support async
  components").
- `name` is a stable, compile-time component identity: `"<module path>#<Name>"`, e.g.
  `"src/components/card#Card"`. Providers use it for hydration/island/resumability markers.
- `key`: `key={k}` is removed from the attributes/props and passed separately (`string` or
  `number`, numbers converted to their decimal string). Missing → `null`.
- A provider may declare attributes that **every component** accepts besides its props
  (`JSX.IntrinsicAttributes`, e.g. sigx's `client:load`): see "Attributes of every component"
  below.

## How the compiler lowers each construct
- **Tag kind:** a lower-case simple name (`div`, `my-widget`) or a namespaced name (`svg:rect`)
  is intrinsic; a capitalised or dotted name (`Card`, `ui.Card`) is a component value.
- **Intrinsic attributes:** each `name={value}` / `name="text"` / bare `name` (= `true`) is
  checked against the tag's field type in `IntrinsicElements`, then coerced to `AttrValue`.
  Unknown names are errors (TS wording: "Property 'clas' does not exist on type …"), except
  names containing `-` or `:` (`data-*`, `aria-*`, `xlink:href`, custom attributes): one the type
  gives (`"stroke-width"?: number`) is checked as any other, as in `tsc`; another only needs to be
  `AttrValue`, as do all attributes of tags containing `-` or `:` (custom elements, `svg:rect`). A field that is not `T | null` is a required attribute (TS2741 when missing).
  Spread `{...obj}` expands `obj`'s fields at compile time (its type must be an object type or a `Record`),
  checked the same way; a later attribute, or a later spread that always has the name, overrides a
  spread field in place, whose value is not checked then. A field a later spread may lack (`n?: T`)
  leaves the earlier value where it does. A field of type `n?: T | null` leaves the attribute out for either.
  The names no type gives, a `Record`'s keys and those an object has that its type lacks, are known
  only at run time: the lists `jsx` is given take them in the place JavaScript gives each
  (`body/expr/jsx/open_spread.rs`, std/lang/hooks/attrs_spread.velt). Of these, a name no tag can
  hold, an event handler's (`on…`), `key`, `ref` and `children` are left out, and so is a function;
  an object other than `style`'s is its text. A provider whose `AttrValue` is `any` gets all but `key`.
- **Component props:** attributes form an object literal checked against `P` (missing required
  fields and unknown fields are errors); spreads merge like object spread. As in `tsc`, an unknown
  name with a hyphen (`data-id`, `aria-label`) is no error: it is given as `{...{ "data-id": v }}` is.
  A name a spread's type has and the props' type lacks, and the keys of a `Record`, are no fields: the
  props have them as extra keys where the program shows those (`body/expr/jsx/whole_spread.rs`). A
  function without
  parameters is a component with props `{}`; a generic component's type arguments are written
  on the opening tag (`<List<number> items={xs} />`, `ast::JsxElement::type_args`, empty only
  when none are written: `<List<>>` is a syntax error; the closing tag takes none) or inferred from
  its props like TS: typed values and children first, then arrow functions (children last when
  one of them is an arrow function). Children go into the
  children field: one child → the child itself, several → an array, each checked against the
  field's type (of several arrays in it, `Part[] | Child[]`, the first that takes every element and text
  among them, or beside a `{expr}` the one that takes what the others do); children with no children field in `P` are an error.
- **Void elements:** a provider that writes some tags without an end tag declares them, as a
  string constant of space-separated tags (an error otherwise):

  ```ts
  export const jsxVoidElements = "area base br col embed hr img input link meta source track wbr";
  ```
  Children of those tags are then a compile error ("<br> is a void element and cannot have
  children"); `{}` and `{/* */}` are no children, and an explicit end tag (`<br></br>`) is
  allowed. Precompiled templates write these tags without an end tag. `std/jsx` and
  `std/jsx/generic` export HTML's list. Without the export, any tag may have children (an XML or
  terminal provider's `<link>`), and templates leave out the end tag of HTML's void elements.
- **Children:** text (after JSX whitespace rules and entity decoding) becomes a `string` child;
  `{expr}` is coerced to `Child`; `{...xs}` passes `xs` as one child; `{/* */}` and `{}` vanish.
  What `true`, `false` and `null` children render is the provider's choice: nothing (`std/jsx`,
  as in React), or a placeholder of its own, e.g. the empty comment `<!---->` that a hydrating
  client aligns its children on (sigx). A provider renders them the same way in both lowerings
  (its `jsxEscape` returns the placeholder) and in its TS runtime.
- **Async:** a component whose return type is `Promise<…>` uses `jsxAsyncComponent`. A provider that
  calls it at creation stores the promise (hybrid promises start it immediately, so siblings load
  concurrently) and awaits it while rendering.

## SSR precompile (optional exports)
When the runtime also exports all of

```ts
type Text = string | number | boolean | null;                      // provider-defined union
function jsxEscape(value: Text): string;                           // escaped text; bool/null: "" or a placeholder
function jsxAttr(name: string, value: AttrValue): string;           // ` name="…"`, ` name`, or ""
function jsxTemplate(strings: string[], slots: Element[]): Element; // strings.length == slots.length + 1
```
the compiler turns every maximal subtree of intrinsic elements into one `jsxTemplate` call (the
shape of Deno's precompile transform, with text folded into the strings):
- static tags, attributes and text are escaped at compile time (rules below);
- a dynamic child whose type is assignable to `Text` and every dynamic attribute are folded into the
  surrounding string with a template literal: `` `<td>${jsxEscape(f.message)}</td>` `` (template
  literals build in place, [rt_abi_async.md](rt_abi_async.md) §12.1, so a row costs what a
  hand-written template costs). A child whose type is `number` (`i64` or `f64`) is written `${n}`
  without `jsxEscape`: a provider renders numbers like JavaScript's `String(n)` in both lowerings. A
  child whose type is `string`, and static text with a `'` (below), goes to

  ```ts
  function jsxEscapeString(value: string): string;                   // optional: escaped string
  ```
  instead when the runtime exports it, so a string is not converted to `Text` to be escaped. It
  must return what `jsxEscape` returns for the same string. Without it, every string part goes
  to `jsxEscape` (or is a slot, when `Text` has no strings); so does a child of any other type
  that holds a string at run time (`string | null`, a `Text`, a branded string);
- every other dynamic part becomes an `Element` slot: components (`jsxComponent(C, props, …)`/
  `jsxAsyncComponent`), fragments, `Element`-typed expressions as they are, and any other
  `Child` (arrays, unions containing `Element`) as `Fragment([v], null)`;
- a subtree with no `Element` slot is `jsxTemplate([html], [])`, or `jsxTemplateString(html)`
  when the runtime also exports

  ```ts
  function jsxTemplateString(html: string): Element;                 // optional: no slots, no arrays
  ```
  which saves the two arrays per call.
- **Lists:** when the runtime also exports

  ```ts
  function jsxList(items: string[]): string;                         // optional: a list's rows
  ```
  and no `jsxTextSeparator`, a child `{xs.map((x) => <tr>…</tr>)}` (an array's `map` with an
  arrow whose body is one intrinsic element, with no declared return type, spread or `key`) whose
  row is a subtree without slots is written into the surrounding string as
  `` ${jsxList(xs.map((x) => `<tr>…</tr>`))} ``: the rows are strings, not elements. `std/jsx`
  joins them; a provider may add its own list markup. Any other list is a slot. The
  source does not change, and nor does its type: the arrow is the compiler's.
- Output is HTML: void elements (`area base br col embed hr img input link meta source track
  wbr`, or the provider's `jsxVoidElements` when it exports them) have no closing tag; any
  other self-closing element is written `<x></x>`.
- **Order:** the parts run in source order, as `tsc`'s calls do. `jsxTemplate(strings, slots)`
  evaluates every string before the slots, so a slot that is followed by a string with a dynamic
  part (`<div><Card n={f()} />{g()}</div>`) is bound to a temporary first, with the strings before
  it. A part that only reads a parameter, a `const` or a variable nothing assigns, of a primitive type,
  is the same whenever it runs: it asks for no temporary (`<div><Card />{title}</div>`). So the
  provider's `jsxEscape`, `jsxEscapeString` and `jsxAttr` must do nothing but give the text.
- An element with an attribute spread or a `key` is not precompiled (it goes through `jsx`);
  its children may still be templates.
- Precompiled output must be byte-identical to rendering the generic lowering (the golden
  `lang/jsx_precompile_equals_generic` checks `std/jsx`).
- The optional exports below (`jsxTextSeparator`, `jsxSoleEmpty`) are read only for the
  precompile lowering: a provider without the four exports above may export them, and they are
  ignored (not even checked).

### Text separator (optional export)
The HTML parser merges adjacent text nodes, so a provider whose client hydrates text nodes one
by one writes a separator between them (sigx: `<!--t-->`). The generic lowering passes every
child, so the provider inserts it itself; in a template string the compiler has folded the text
together, so a precompiling provider declares the separator instead:

```ts
export const jsxTextSeparator = "<!--t-->";   // a string constant (an error otherwise)
```
The compiler then writes it between two adjacent **text parts** of one element: static text
and dynamic `Text` children, in any combination (`<p>Count: {n}</p>` →
`"<p>Count: <!--t-->" + jsxEscape(n) + "</p>"`, `<p>{name}{n}</p>` →
`jsxEscape(name) + "<!--t-->" + jsxEscape(n)`).
- Tags break adjacency (`<p>a<b>x</b>c</p>` has no separator); `{}` and `{/* */}` do not, as
  they are no children.
- `true`, `false` and `null` are boundaries, not text: no separator goes next to them (the
  provider renders its placeholder, "Children"). A child whose type is only `boolean` or `null`
  is a boundary at compile time; one whose type mixes them with text (`string | null`) is tested
  at run time, with the value read once. All other separators are part of the constant strings,
  so a template costs nothing extra.
- An empty string is text (`a{""}b` → `a<!--t--><!--t-->b`, as sigx renders it).
- Between a template string and a slot (a fragment, a component, an element child), only the
  provider knows what the slot renders, so the separator there is the provider's: a non-empty
  template string starts with text unless it starts with `<`, and ends with text unless it ends
  with `>` (escaped text contains neither, and the separator and placeholders are comments),
  and an empty one is no boundary. This is how the separator crosses fragments and components
  (`<p>{a}<>{b}</></p>` → `a<!--t-->b`).
- An empty string at a slot edge would be invisible there (`<p>{s}<Name/></p>` with `s == ""`
  must render `<p><!--t-->ada</p>`, as in the generic lowering). So a dynamic text child whose
  type has a `string` member (other than a non-empty literal) and that is next to a slot,
  possibly through other such children, is a slot `Fragment([v], null)` itself, and the
  provider renders it as in the generic lowering. Numbers, booleans, `null` and static text are
  never empty and stay in the strings.
- A provider that exports a separator must render `true`, `false` and `null` as a non-empty
  placeholder that starts with `<` and ends with `>` (sigx: `<!---->`). The compiler does not
  check this. If it rendered them as `""`, a `null` would be a boundary inside a template
  string (`<p>{a}{null}{b}</p>` → `ab`) but invisible to the provider next to a slot
  (`<p>{a}{null}<Name/></p>` → `a<!--t-->ada`), and no generic renderer matches both.
- Without the export nothing changes. The generic lowering ignores it.

The golden `lang/jsx_text_separator` renders the cases above through a provider in both
lowerings.

### Sole child (optional export)
A runtime that receives one child as itself and several as an array may render a `true`,
`false` or `null` child differently when it is its element's only child. sigx renders
`<p>{x}</p>` with `x = null` as `<p></p>`, but `<p>{x}a</p>` as `<p><!---->a</p>`. The generic
lowering passes every child, so the provider sees how many there are. `jsxEscape` and
`Fragment` see only the value, so a precompiling provider declares what such a sole child
renders as instead:

```ts
export const jsxSoleEmpty = "";   // a string constant (an error otherwise)
```
The compiler then writes it in place of a `{expr}` or `{...expr}` child that is the only child
of a precompiled element (`{}` and `{/* */}` are no children) and is `true`, `false` or `null`:
- A child whose type is only `boolean` or `null` is the export's string at compile time
  (`<p>{false}</p>` → `"<p></p>"`); any other expression is still evaluated.
- A text child whose type mixes them with text (`string | null`) is tested at run time, with the
  value read once: `jsxEscape(v)` when it is text, the export's string otherwise.
- A slot child whose type has a `null` or boolean member (`JSX.Element | null`) is the slot
  `Fragment([v], null)` when it is something else, and `jsxTemplate([sole], [])` when it is not.
- Static text, elements, components and arrays are rendered as without the export, and so is a
  child that has siblings.

Without the export nothing changes, and the generic lowering ignores it. The golden
`lang/jsx_sole_child` renders these cases through a sigx-like provider in both lowerings.

### SSR precompile of an automatic runtime
An automatic runtime (TypeScript's `react-jsx`, above) that also exports

```ts
function jsxTemplate(strings: string[], slots: Slot[]): Element; // a vnode holding the markup
function jsxEscape(value: Text): string;                         // its parameter type is `Text`
function jsxAttr(name: string, value: any): string;              // ` name="…"`, ` name`, or ""
function jsxSoleChild(value: any): Element;                      // an element's only child
export const jsxRuntimeAttributes = "ref model model: modelModifiers use: client: slot"; // optional
```
(sigx's `runtime-core/src/jsx-precompile.ts`) gets the template lowering above for its host
elements, in a server build; `tsc` and a browser build never call these. It writes exactly what
the runtime's server renderer writes for the same `jsx()` tree, and differs from the provider
contract where such a runtime differs from a provider:
- **Attributes** are checked as `tsc` checks them (`JSX.IntrinsicElements[tag]`, as for a `jsx()`
  call), and every one, static ones too, goes through `jsxAttr(name, value)`: the runtime's own
  rules decide what is written (sigx writes `className` as `class`, a `style` object as CSS, and
  leaves out `on*` handlers), so no attribute is folded at compile time.
- **Not precompiled** (a `jsx()` call; its children may still be templates): an element with a
  spread, a `key`, a `children` attribute, an attribute named in `jsxRuntimeAttributes` (a name
  ending in `:` is a prefix: sigx's `use:show`, `model`, `ref`, `client:load` need its `jsx`, and
  its renderer reads `slot`), or children `tsc` checks against a typed `children` field (sigx's is
  `any`, so its elements are precompiled). `jsxRuntimeAttributes` must be a string constant (an
  error otherwise). A runtime lists every attribute its renderer reads from a child's props, not
  only the ones its `jsx` consumes: a template keeps no props, so such a read finds nothing (sigx's
  `namedSlotFor` reads `slot`; without it `<Card><p slot="extra">x</p></Card>` lands in the default
  slot).
- **Slots** are components and fragments as `jsx()` calls, and any child whose type is not
  assignable to `jsxEscape`'s parameter (an array, a vnode, a union with one, `any`, `unknown`) as
  it is: `jsxTemplate` normalizes each slot as `jsx()` normalizes one of several children (sigx:
  `null` and booleans are `<!---->`, an array a fragment). The slot type is the element type of
  `jsxTemplate`'s `slots`; sigx's is `any`, so a slot is passed as its `children` prop would be. An
  element's only such child is `jsxSoleChild(v)`, which renders it as `jsx()` renders an element's
  `children` prop (`null` and booleans as nothing). Text children are written through `jsxEscape`
  as above.
- **Evaluation order** is the source order, as for `tsc`'s calls. `jsxTemplate(strings, slots)`
  evaluates every string before the slots, so a slot that is not a literal and is followed by a
  string that is not one either (a call, or a read of what the slot reads: `{b.v}<span
  title={set()}>`) is bound to a temporary first, with the strings before it.
- `jsxTextSeparator`, `jsxSoleEmpty` and `jsxVoidElements` are read as for a provider; the
  runtime's `Text` export, if any, is not (sigx's is a symbol).
- `jsxTemplate` must take `(strings, slots)` with `slots` an array and `jsxEscape` one parameter
  (an error otherwise). Without all four functions the runtime is a plain automatic runtime.

The golden `lang/jsx_sigx_precompile_equals_generic` renders a page through a sigx-shaped runtime
with and without these exports (text, numbers, only children, attributes, slots, evaluation
order) and prints what Node prints for it (its twin: `bench/sigx_precompile/twin.mjs`);
`lang/jsx_sigx_precompile_calls` checks that the elements above stay `jsx()` calls, and
`lang/errors/jsx_runtime_attributes_not_string` and `lang/errors/jsx_automatic_template_shape` the
messages.

## Writing to an output (optional exports)
A runtime with the provider contract may ask for its JSX to be written to an output of its own, in
source order, with no element made for it. It asks by exporting `jsxWriteChild`; the compiler knows
nothing of what the output is (text, a list of numbers, calls of a drawing library). Without that
export nothing in this section applies.

| Export | Gets | |
|---|---|---|
| `Out` | a type, usually a class: the output | needed |
| `jsxWriteText(out, text: string)` | a `string` child, and the text between tags, unescaped | needed |
| `jsxWriteChild(out, child: Child)` | every other child: `null`, booleans, numbers, elements that are values, arrays | needed |
| `jsxWritten(write: (out: Out) => void): Element` | what a function that only writes gives where JSX is a value, as an element; with `jsxWriteMarkup` also an intrinsic element that is a value | needed |
| `jsxWriteAttr(out, name: string, value: AttrValue)` | an attribute of an intrinsic element; declared as `jsxWriteAttr<V>(out, name: string, value: V)`, a value that is a text, a number or a boolean by its type, also by a literal type, an enum or a smaller number type, as a `string`, `number` or `boolean`, a function as the function it is, and any other (one that may be `undefined`, a union, an object, an `any`) as an `AttrValue`; such a runtime tells them apart by `typeIs<V, …>()` and needs a case for `AttrValue` | for intrinsic elements: without these they are values, made by `jsx` |
| `jsxWriteMarkup(out, markup: string)` | their parts known at compile time, folded and escaped as in a template ("SSR precompile"): tags, attributes written `a="text"`, and text between tags, without a `'`. Never the value of an expression, not of a literal or a constant either | with it, this one |
| `jsxMarkupBuilder(out): StringBuilder` | nothing: it gives the `StringBuilder` of `velt/text` that `jsxWriteMarkup` appends to, and the same markup is appended there in place of that call, as fast as a program written by hand (`velt dev` makes the call). So nothing may hang on a call of `jsxWriteMarkup`: no state, and no look at what stood before. The function is called for each piece, and may give another builder each time | optional, with `jsxWriteMarkup` |
| `jsxWriteOpen(out, tag: string)`, `jsxWriteClose(out, tag: string)` | before an element's attributes, and after its children (every element is closed, a void one too) | or these two |
| `jsxWriteKey(out, key: string \| number)` | a `key`, just before the element or component that has it | optional |

They return `void`. A set with parts missing is an error, and so are `jsxTextSeparator` and
`jsxSoleEmpty` beside them. An automatic runtime ("Automatic runtimes") can't ask.

### Which functions write
- **An arrow function given where `(…, out: Out) => void` is expected**, `Out` the one of the
  runtime of the file it is in or a class that extends it. One that doesn't name the output, `(props) => <li/>`, gives it
  everything it returns. One that does, `(props, out) => …`, writes by hand: of what it returns only
  JSX, and a value that is or may be an element or a list of them, is written. `return;` writes nothing. An `async` one doesn't write.
- **A function used as a tag that returns JSX**, `function Row(props) { return <li/>; }`. It is
  compiled twice where its module's runtime asks: as it is, and as a function that writes, which only
  written JSX calls. Not one that is `async`, a generator or overloaded, whose props are optional or
  have a default, that declares functions or types in its body, or that returns JSX from inside a
  `try`.
- **The function of a written list** (below).

JSX that would be made and dropped is an error in such a file: what an arrow function gives where a
function type without a result is expected and the output is another (of a class that `Out` extends,
say, whose other outputs this JSX can't be written to), and an element that is a statement by itself.

### What is written
- `<C … />` is `C(props, out)` when `C` is a function of the second kind, or any value of a type
  `(props: P, out: O) => void` or `(out: O) => void` (also an object with that call signature),
  where `O` is `Out` or a type it is assignable to, such as a class it extends. The compiler looks at
  the type alone. `jsxComponent` is not called: whatever goes around such a function is the business
  of whoever made it.
- `c ? <a/> : <b/>` and `c && <a/>` are an `if`, also with a list in them; what `c` is when it doesn't
  hold (`false`, `undefined`, `0`) goes to `jsxWriteChild`. Not with a `c` that is a call's text or number.
- `xs.map((x, i) => <li/>)` of an array, also with a block body, is `xs.forEach` with the same
  function, which writes, where an array in `Child` holds elements (`Part[]` for an `Element` that
  extends `Part`).
- Everything else is a value, and goes to `jsxWriteChild`: JSX in a
  variable, a prop or `children`, an element with a spread, an `async` component (through
  `jsxAsyncComponent`), a component in a runtime with `IntrinsicAttributes`, another callback's JSX.
- With `jsxWriteMarkup`, an intrinsic element that is a value (between a component's tags, in a
  variable or a prop) is `jsxWritten((out) => …)` too, with a function that writes it, and `jsx` is not
  called. What is in the element is evaluated where the element stands, in the order `jsx(…)` evaluates
  it: attributes, children with the elements, conditions and lists among them, `key`. Only the writing
  waits, and may happen more than once. An array or object in it is held, not copied: what is pushed to the
  array later shows, as with `jsx(…)`. Not an element with a spread or an attribute of
  `jsxRuntimeAttributes`, nor one with a `key` in a runtime without `jsxWriteKey`: `jsx` makes those.
- JSX returned from inside a `try` is a value too: caught there, a throw would leave half of it in
  the output.

A runtime's written output must be what its elements give for the same JSX; the compiler chooses
between the two.

### Children that are no markup (optional exports)
In some tags what stands between them is no markup: a browser reads the text of a `<script>` as it
is, with no `&lt;` in it, and ends it at the first `</script>`. Which tags these are is the runtime's
to say; the compiler knows no tag. A runtime with `jsxWriteMarkup` may export both of:

| Export | Gets |
|---|---|
| `type RawChildren = "script" \| "style"` | nothing: a text literal type, or a union of them, with the names of the tags |
| `jsxWriteRaw(out, tag: string, open: string, fixed: boolean, child: Raw, source: boolean): void` | each child of a written element with such a tag |

- `child` is one value, checked against the type the runtime gives that parameter (any name; a
  text, a number, whatever it can write there). A condition is not made an `if` and a list no
  `forEach`: each `{…}` is evaluated and given whole, in source order. An element between such tags
  is a value too, and an error where the parameter's type takes no `Element`.
- `tag` is the tag's name. `open` is the markup the element opens with as far as the source says it,
  `<script type="module">`: the tag and the attributes that are folded into markup, in their order,
  as `jsxWriteMarkup` gets them. `fixed` is `false` where that is not all of it: an attribute with a
  value of the program, or one with a `'`, went to `jsxWriteAttr` and is missing in `open`.
- `source` is `true` where the child is text of the source itself: text between the tags, or a text
  literal in braces, in quotes or as a template without values (`{"go()"}`). It is `false` for all else,
  whatever it holds: a module's constant that is a literal, a name from another module, `"a" + b`, a
  condition of two texts. So a runtime may trust `true`: who wrote the page wrote this text, and
  nothing a user or a file gave is in it. (A name that package.velt's `define` gives a text is that text
  in the source.) A `jsxWriteRaw` may leave this parameter out.
- Text of the source between such tags is a child like every other: `jsxWriteRaw` gets the text it
  stands for in JSX, its entities read and nothing escaped. `<script>a &lt; b</script>` and
  `<script>{"a < b"}</script>` give it the same `a < b`. It is never folded into markup, where it
  would be escaped and a browser would not undo that.
- **Each piece must be safe by itself.** `jsxWriteRaw` gets one child at a time, and the pieces join
  in the output: in `{"</scr"}{"ipt>"}` neither holds a `</script`, and together they end the tag. So
  a runtime can't look for the closing tag in a child. It lets no `<` out that what follows could
  make one of: a `<` before a `/` or a `!`, and one that is the last character of the piece, is
  written another way (`\u003c` in a script, `\3c ` in a style) or refused. The golden's runtime
  does the first. (Writing every `<` so is right for JSON and other data, and breaks code such as
  `a < b`.)
- `null`, `undefined` and `false` are children too (`{cond && "text"}` gives `false`): where a
  runtime's parameter takes them, it writes nothing for them, as for any child.
- Only a written element: one that the runtime's `jsx` makes (with a spread, an attribute of
  `jsxRuntimeAttributes`, a `key` without `jsxWriteKey`) gets its children as every element does,
  and what they are there is the runtime's own business. An element that is a value and is written
  later (`jsxWritten`) is a written one.
- A void element of the runtime (`jsxVoidElements`) stays one when `RawChildren` names it too: no
  child, no closing tag.
- A runtime without `RawChildren`, and an element with another tag, is compiled as without this
  section. `RawChildren` that is no type of tag names, one without `jsxWriteRaw` or with one of
  another form, and one in a runtime without `jsxWriteMarkup` are errors.

The golden `lang/jsx_written_raw` shows it, and `lang/errors/jsx_written_raw_*` the messages.

### Order
Everything runs in the order it is written, as TypeScript's `jsx()` calls run it: an element's
attributes, its children, then its `key` (with `jsxWriteKey`, the `key` first). Each value is written
before the next is evaluated, and a function used as a tag is read before its props are evaluated and
runs where it stands, before what follows it, as with a provider that calls components at once.
- **After a throw** the output has what was written until then. A runtime that catches one, to show
  something in its place, takes its own output back to where it was (a mark before, a cut after); the
  golden's `guarded` does.
- **Parts that wait.** A function that writes never waits. An `async` component is started where it
  stands, and its element, which may not be done, goes to `jsxWriteChild` before the next part is
  evaluated: so the next one starts without waiting for it, as in elements, and the places they have in
  the output are the source's. What to do with the place until it is done is the runtime's choice.

The goldens `lang/jsx_written_text` (a page as elements and written, with what ran),
`lang/jsx_written_numbers` (an output that is no text), `lang/jsx_written_functions`,
`lang/jsx_written_values`, `lang/jsx_written_held` (elements that are values), `lang/jsx_written_outputs`, `lang/jsx_written_async` and `lang/jsx_written_markup` (what is markup and what
is not) show all of it, `lang/jsx_component_second` a component's second parameter, and
`lang/errors/jsx_written_*` the messages.

## Attributes of every component (optional exports)
TypeScript checks a component element's attributes against `Props & JSX.IntrinsicAttributes`:
`IntrinsicAttributes` lists attributes that every component accepts besides its own props. Velt
does the same. sigx's island directives are the use case (`<Counter client:load />`,
`client:visible`, `client:media="(min-width: 768px)"`):

```ts ignore
export type IntrinsicAttributes = {
  "client:load"?: boolean;
  "client:media"?: string;
};
// <Counter client:load start={1} /> → jsxComponentAttributes(Counter, { start: 1 }, null,
//   "src/counter#Counter", ["client:load"], [true])
function jsxComponentAttributes<P>(component: (props: P) => Element, props: P,
                                   key: string | null, name: string,
                                   names: string[], values: AttrValue[]): Element;
```
- **Typing is TypeScript's.** An attribute of a component element that is not one of its props is
  looked up in `IntrinsicAttributes`. Its value is checked against the declared type, with the
  same errors as `tsc`:
  - `Property 'client:lod' does not exist on type 'IntrinsicAttributes & CounterProps'. Did you
    mean 'client:load'?`;
  - a value of the wrong type;
  - a required field that is missing;
  - the same attribute twice.

  An optional field's value is checked against its declared type, so an optional value (a
  forwarded optional prop, an optional field of a spread source) is accepted, as `tsc` accepts
  it; a mismatch names the type without `| undefined`, as `tsc` reports it
  (`not assignable to type 'string'`). A spread source may give these attributes, and a prop of
  the same name counts as given (its value must fit both types, as `tsc` intersects them).
  `key` keeps its own handling. The names are usually quoted property names, since they hold a
  `:`.
- **At run time** such an attribute is not in the props: Velt's props have a fixed layout. A
  component element with at least one of them calls `jsxComponentAttributes`, with the names and
  the values converted to `AttrValue` (a bare attribute is `true`, a written optional value that
  is absent is `undefined`, or `null` when `AttrValue` has no `undefined`), in source order and
  evaluated in source order with the props (above).
  An attribute given by a spread source is passed too. Each name is passed once: a later value
  replaces an earlier one in its place, as in an object, whether it is written or comes from a
  spread source. An optional field that a spread source does not have keeps the earlier value,
  and without one is not passed, as the props object has no such key (the arrays may then be
  empty). An element without any calls `jsxComponent`.
- **Required.** A provider whose `IntrinsicAttributes` declares fields besides `key` must export
  `jsxComponentAttributes` with these six parameters. `key`, `name`, `names` and `values` must
  take `string | null`, `string`, `string[]` and `AttrValue[]`. `IntrinsicAttributes` must be
  an object type whose fields convert to `AttrValue` (an optional field's `T | undefined`, whose
  `undefined` an `AttrValue` with `null` and no `undefined` gets as `null`; so `AttrValue`
  includes `null` or `undefined` when a field is optional). All of this is checked once, when
  the provider is loaded: a mismatch is one error, not one per element.
- **Async components** take no such attribute (an error), since `jsxComponentAttributes` takes a
  synchronous component. Intrinsic elements are unaffected: `xlink:href`, `client:x` and other
  namespaced names on them are ordinary attributes.
- **Precompile.** Component calls are template slots, so these attributes work the same in both
  lowerings.
- **The same source under `tsc`.** The TypeScript runtime declares the same
  `JSX.IntrinsicAttributes`, as sigx does through its `ComponentAttributeExtensions`
  augmentation, so `tsc` and Velt accept and reject the same `.tsx`.
- **Editors.** Velt's language server completes these attributes after a component's props,
  shows their type and docs on hover, and reports the errors above as diagnostics.

The golden `lang/jsx_intrinsic_attributes` renders them through a provider in both lowerings.

## Escaping (all providers that render HTML)
- Text and attribute values: `&` `<` `>` `"` → `&amp;` `&lt;` `&gt;` `&quot;`, and `'` as the
  provider writes it: `&#x27;` in `std/jsx` (as react-dom), `&#39;` in sigx and in `velt/text`'s
  `escapeHtml` (`std/text/html.velt`).
- `true` attributes render as the bare name, `false`/`null` attributes are omitted. An attribute
  whose value is `undefined` (`title={props.title}` with `title?: string`) is omitted as well.
- The precompile lowering escapes static text and attribute values at compile time with the four
  replacements every provider shares; static text or an attribute value that contains a `'` is
  passed to `jsxEscape` (`jsxEscapeString` when exported) or `jsxAttr` at run time instead (as
  one text part: no separator inside it), so the provider's own apostrophe appears in both
  lowerings.
- Raw HTML only through an explicit provider API (`std/jsx` `raw(html)`), never by default.

## `std/jsx` specifics
`std/jsx` (default) implements the generic and precompile functions, has no event-handler attributes
in `IntrinsicElements` (so `onClick` is a compile error: "the JSX provider '<source>' declares no
event handlers: …"), and offers `renderToString(el)`, `renderToStringSync(el)` (an element without
async components), `renderToStream(el)` (a `BodyStream` for a `Response` body, sent in chunks at
async component boundaries) and `raw(html)`. Its runtime is `std/jsx/jsx-runtime`;
`std/jsx/generic/jsx-runtime` is the same provider without the precompile exports (it keeps
`jsxVoidElements`).

## Extending `IntrinsicElements`
A provider usually starts from std's HTML types rather than copying them: `velt/jsx`
exports std's `IntrinsicElements`, and `velt/jsx/attrs` the attribute types it is made of
(`HtmlAttrs`, `ButtonAttrs`, …). An intersection extends either one, and a field present in
both parts merges recursively, so `Html & { button: Events }` gives `<button>` std's attributes
plus the handlers. `Omit` replaces an attribute's type (an intersection only narrows one):

```ts ignore
import type { IntrinsicElements as Html } from "velt/jsx";
import type { HtmlAttrs } from "velt/jsx/attrs";
import type { Style } from "velt/jsx";

export type Handler = () => void;
export type AttrValue = string | i64 | f64 | bool | Style | Handler | null;
type Events = { onClick?: Handler; onInput?: Handler };

export type IntrinsicElements = Html & {
  button: Events;                                       // std's ButtonAttrs & Events
  input: Events;
  section: Omit<HtmlAttrs, "style"> & { style?: string }; // only the string form
};
```

A provider whose attributes include handlers adds the handler type to `AttrValue` (every attribute's
type must convert to it) and decides what its `jsx` does with them; a server renderer drops them. A
provider-contract runtime's `IntrinsicElements` is its own export, the one definition: a global
`JSX.IntrinsicElements` declared elsewhere does not extend it (only an automatic runtime without a
`JSX` namespace reads global declarations, above). `tests/golden/lang/_jsx_events/jsx-runtime.velt`
is a complete provider (used by `lang/jsx_extend_intrinsic`).

## Known compatibility gaps (each is a compile error, never a behavior difference)
- Class components, `ref`, and TS's `JSX.LibraryManagedAttributes` are not supported.
  `JSX.IntrinsicAttributes` is supported (above).

