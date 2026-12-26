# todo-api

A JSON REST API over a todo list, grown from `examples/todo_api.velt`: routing, validation with
typed errors mapped to status codes, shared state behind a `Mutex`, and a store saved as a JSON
file (atomic rewrite).

```sh
PORT=8090 TODO_DB=todos.json velt run
curl -X POST localhost:8090/todos -d '{"title":"write docs","tags":["work"],"priority":"high"}'
curl 'localhost:8090/todos?done=false&tag=work'
curl -X PATCH localhost:8090/todos/1 -d '{"done":true}'
curl -X DELETE localhost:8090/todos/1
```

| Route | |
|---|---|
| `GET /todos[?done=true\|false][&tag=t]` | list, filtered |
| `POST /todos` `{ title, priority?, tags? }` | create → 201 |
| `GET /todos/:id` | one todo |
| `PATCH /todos/:id` `{ title?, done?, priority? }` | update (all fields validated before any change) |
| `DELETE /todos/:id` | → 204 |

Errors are `{"error":{"code","message"}}` with 400 (`invalid`, `bad_json`), 404 (`not_found`) or
405 (`method_not_allowed`). Titles are trimmed, 1–200 characters; priority is `low`, `normal`
(default) or `high`; tags are lower-cased and de-duplicated, at most 10.

**Storage.** The JSON store keeps the list in memory and, after every change, writes the whole list
to `$TODO_DB` (default `todos.json`) via a temp file + rename. Ids go on
from max(id) + 1 after a restart. The router is generic over the `TodoRepository` interface, so a
store on a database (the packages of [velt-lang/db](https://github.com/velt-lang/db)) can take its
place; interface methods can't throw yet, so they return their `ApiError` and a small adapter wraps
the store's ordinary throwing methods.

| File | What |
|---|---|
| `src/model.velt` | `Todo`, request bodies, `ApiError` / `ValidationError` / `NotFoundError`, validation |
| `src/store.velt` | `TodoStore`: list/get/create/update/delete in memory, JSON snapshot |
| `src/repository.velt` | `TodoRepository` interface, `JsonRepository` adapter |
| `src/api.velt` | `route(store, method, path, query, body)` → `{ status, body, changed }` (no sockets) |
| `src/server.velt` | `std/http` server, `shared<Mutex<S>>`, JSON persistence |
| `tests/*.test.velt` | `velt test` (router, validation) |
| `demo.velt` / `demo.out` | real HTTP session incl. restart; a golden in `cargo test --workspace --test golden` |
