# {{name}}

A Velt library: text helpers (`slugify`, `truncate`, `WordCounter`).

```sh
velt test                # run tests/*.test.velt
velt doc                 # HTML API docs from the /** */ comments -> target/doc/index.html
velt fmt
velt publish             # to the registry named by $VELT_REGISTRY or package.velt's `registry`
```

Using it from another package:

```sh
velt add {{name}}                        # from the registry
velt add {{name}} --path ../{{directory}}     # or straight from a directory
```

```ts
import { slugify } from "{{name}}";
```

| File | What |
|---|---|
| `src/lib.velt` | the public API: every `export` |
| `tests/lib.test.velt` | `velt test` |
