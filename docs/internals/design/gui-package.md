# A GUI package (#2187 step 9's app layer)

Status: accepted (owner, 2026-12-13: every recommendation below); Linux/X11 implemented in
`packages/gui`. Issues: [#4903](https://github.com/velt-lang/velt/issues/4903), [#2187](https://github.com/velt-lang/velt/issues/2187).

Design for the app layer of #2187 step 9: a package under `packages/` that lets a Velt program open desktop windows, take input and run an event loop, GPUI-style, on top of the two generic primitives std already has (`spawn(t, { on: firstThread })` / `isFirstThread()`, and `ForeignLoop.run / runReady / fd` with `ForeignLoopWake`; #4605, #4612, #4689). Core Velt keeps no main-loop concept (owner, 2026-12-07): everything here is a package, Velt plus `declare c` to C built from bundled sources.

## 1. Prior art

| | Windows | Input | Event loop | Rendering | Threads |
|---|---|---|---|---|---|
| **GPUI** (Zed) | own platform layer per OS (AppKit via objc, Win32, Wayland/X11) | typed events dispatched to views; actions and keymaps | the platform's (`NSApplication.run`, a Win32 pump, calloop on Linux) | its own GPU scene renderer (Metal, DirectX, Vulkan via blade) | `ForegroundExecutor` (`!Send` tasks on the main thread) + `BackgroundExecutor`; work is posted to the main queue |
| **winit + wgpu** | winit, per OS | `WindowEvent` enum to an `ApplicationHandler` | winit owns it (`EventLoop::run_app`); `EventLoopProxy::send_event` wakes it from other threads | wgpu (Vulkan/Metal/DX12/GL) on a raw window handle | the loop on the main thread; async runtimes on other threads talk through the proxy |
| **Tauri / wry** | tao (a winit fork) | DOM events in the webview, IPC to Rust | tao's | the OS webview (WKWebView, WebView2, WebKitGTK) | Rust commands on tokio; the UI thread posts via the proxy |
| **Slint** | its own backends (winit, Qt, linuxkms) | `.slint` callbacks | `slint::run_event_loop`; `invoke_from_event_loop` posts closures from any thread | its own (femtovg/Skia/software) | UI objects `!Send`; `upgrade_in_event_loop` |
| **.NET WinForms / MAUI** | Win32 HWNDs / per-OS handlers | events on controls | the message pump (`Application.Run`) | GDI+/Direct2D / native controls | UI thread; `await` resumes there through `SynchronizationContext` (`PostMessage`); `Invoke`/`BeginInvoke` from others |
| **SwiftUI** | `WindowGroup` scenes | gestures and actions on views | `NSApplication`/`UIApplication` in `CFRunLoop` | Core Animation | `@MainActor` (checked by the compiler); `Task { @MainActor in … }` posts to the main queue |
| **Flutter's embedder** | the embedder makes the window | the embedder forwards pointer/key events (`FlutterEngineSendPointerEvent`) | the embedder's; the engine posts tasks back through `FlutterTaskRunnerDescription` (post + "runs on this thread?") | the engine (Skia/Impeller) into a GL/Metal/Vulkan surface the embedder gives | platform, UI, raster and IO task runners; the platform runner is the main thread |

What carries over to Velt:
- **The loop belongs to the toolkit and the executor is its guest** (GPUI, winit, Flutter): that is exactly `ForeignLoop.run` + `runReady()`, with a thread-safe wake (`EventLoopProxy`, `PostMessage`, `glfwPostEmptyEvent`) as `ForeignLoopWake.callback`.
- **The UI thread is a place tasks run, and `await` resumes there** (.NET's `SynchronizationContext`, SwiftUI's `@MainActor`, GPUI's foreground executor): `spawn(t, { on: firstThread })`.
- **Events as typed values to handlers** (winit's `WindowEvent`, GPUI's events), handlers that can await (C# `async` handlers), and posting work to the UI from any task (`invoke_from_event_loop`, `BeginInvoke`): a spawn onto the first thread.
- **Rendering is a separate layer** over the window (wgpu over winit; Flutter's embedder gives a surface): not in the first step.

## 2. The package's shape

Name: `packages/gui`, imported as `"velt/gui"` (#6262).

```ts planned
import { App, Key } from "velt/gui";

export async function main(): Promise<void> {
  // App.run: on the first thread, the toolkit's loop hosts the executor until the body returns
  // or the last window closes.
  await App.run(async (app) => {
    const win = app.openWindow({ title: "Count: 0", width: 320, height: 200 });
    let count = 0;
    for (;;) {
      const e = await win.next();               // a typed event; null once the window closed
      if (e === null) break;
      if (e.kind === "key" && e.pressed && e.key === Key.Space) {
        count += 1;
        await sleep(10);                        // handlers may await: the loop keeps running
        win.setTitle(`Count: ${count}`);
      }
    }
  });
}
```

**The main-thread handle: `App`.** `App.run(body)` may be called from any task. It spawns itself `{ on: firstThread }`, initializes the backend there, starts `body(app)` as a task on the first thread, and then awaits `ForeignLoop.run(loop, wake)`. `app` and every `Window` are usable only on the first thread: each method checks `isFirstThread()` and stops the program with a message otherwise (owner question Q3 on compile-time isolation: not now, as step 9's design said for std). Tasks the body spawns `{ on: firstThread }` may use them too.

**`App.run()` over `ForeignLoop.run`.** The loop closure is Velt (owner of the C loop's calls, not a task):

```ts planned
() => {
  while (!app.done) {
    const ms = ForeignLoop.runReady();          // timers, sockets, tasks of the first thread
    unsafe { glfwWaitEventsTimeout(ms < 0 ? FOREVER : ms / 1000.0) }  // callbacks queue events
  }
}
```
with `ForeignLoopWake.callback(gui_wake, null)`, a two-line C function in the package's `native/` that calls `glfwPostEmptyEvent()` (thread-safe in GLFW). Other workers' and C threads' wakes, timers and the first thread's sockets reach the loop through std's relay (Linux/macOS; Windows when std's relay lands).

**Windows and events as Velt types.** `Window` (open, `setTitle`, `size`, `close`, `next()`), `WindowOptions`, and `Event`, a union of plain structs: `key` (`Key`, `pressed`, `repeat`, `mods`), `text` (a code point), `mouseMove` (x, y), `mouseButton`, `scroll`, `resize`, `focus`, `close`. The toolkit's C callbacks are top-level Velt functions as `CFunction<F>` (#4617): they run at once on the first thread inside `glfwWaitEventsTimeout`, with no task on the stack (step 9's design, §"Callbacks"), find the window by its handle, and push the event to the window's queue, waking the task waiting in `next()`. They never call user code, so a handler's error can't unwind into C.

**How handlers run.** User code runs in tasks on the first thread: the body, or tasks it spawns `{ on: firstThread }`. `await` is allowed anywhere; while a handler awaits, the loop goes on (events queue, timers fire, other first-thread tasks run). Events of one window come out of `next()` in order; a program that wants each event handled concurrently spawns per event (owner question Q5). A `win.on(kind, handler)` convenience can come later on top of `next()`.

**Posting work to the UI.** From any task: `await spawn(work(), { on: firstThread })` (std's primitive, documented by the package as "on the UI thread"). The spawn wakes worker 0, which wakes the loop through the `ForeignLoopWake`.

**One app at a time.** GLFW is one per process, and an app's end terminates it: `App.run` throws while another app runs, nested in it or beside it.

**Shutdown.** `app.quit()`, the body returning, or the last window closing sets `done` and posts a wake; the loop closure returns, `ForeignLoop.run` resolves (it waits for wakes in flight), windows are destroyed, `glfwTerminate()` runs, and `App.run` resolves with the body's result (or rethrows its error). Windows dropped earlier are destroyed by their `Disposable`. `process.exit()` from any task works as step 9 says (handed to worker 0, which wakes the loop). Closing a window is an event (`close`), not a destruction: the program decides (the counter quits).

## 3. Backend options

| | (a) one C library: GLFW 3.4 | (a') one C library: SDL3 | (b) native per OS | (c) hybrid: (a) now, (b) later behind the same API |
|---|---|---|---|---|
| One API on macOS/Windows/Linux | yes (X11 and Wayland at run time) | yes, plus mobile | three bindings to write and keep equal | yes; per-OS polish later |
| Event loop fit | `glfwWaitEventsTimeout` + thread-safe `glfwPostEmptyEvent`: fits `ForeignLoop` exactly | `SDL_WaitEventTimeout` + `SDL_PushEvent`: same | best: real run loops, modal/live-resize handled (CFRunLoop source, `PostMessageW` to a message window) | (a)'s, then (b)'s |
| Live resize / modal loops | Windows: the move/size modal loop blocks `glfwWaitEvents` (callbacks still fire, timers wait); macOS similar | same as GLFW | handled through step 9's wakes | fixed when (b) lands |
| CI testability | Xvfb (installed on GitHub's Ubuntu runners), `GLFW_PLATFORM_NULL` for logic-only tests | Xvfb, `SDL_VIDEODRIVER=dummy`/offscreen | Xvfb for X11; macOS/Windows runners have a desktop session | (a)'s |
| Bundled sources with zig | ~20 C files (~25k lines), plain C, no configure step; zlib license | ~500 files, ~400k lines, generated config headers; zlib license | none to bundle on macOS/Windows; Xlib/Wayland headers on Linux | (a)'s |
| New runtime Rust | none | none | none | none |
| Size | ~200 KB per target | ~1.5-2 MB | smallest | (a)'s |
| Rendering | GL/Vulkan contexts, or none (`GLFW_NO_API`) for WebGPU | GL/Vulkan/Metal, `SDL_Renderer` 2D, SDL_GPU | WebGPU on the native handle | WebGPU (wgpu-native's C API) on the window's native handle, later |

**Recommendation: (c), starting with GLFW.** GLFW is small enough to vendor like the `velt/db/sqlite` package's amalgamation, compiles with plain `zig cc` on every target, and its blocking wait plus thread-safe empty event is exactly the shape `ForeignLoop` was built for. SDL3 gives more (audio, gamepads, a 2D renderer) but is ~15x larger and needs a generated configuration per target; nothing in the first steps needs it. Native backends (AppKit through the Objective-C runtime's C API, Win32, Wayland) can replace GLFW per OS later without changing the Velt API, when live resize and modal loops matter.

Rendering is a later PR: WebGPU through wgpu-native's C API (`webgpu.h`, a prebuilt library per target, as the design's `system`/prebuilt path), surface from GLFW's native handle; or GLFW's GL context as a stopgap.

## 4. What the package needs that std/tooling lack (none blocks Linux)

1. **Include directories for a `sources` library.** `velt native build` compiles with `-I<package root>` and refuses reads outside `native/` (crates/vpm/src/native/c_build.rs). GLFW's X11 backend includes `<X11/Xlib.h>` etc. (headers only: GLFW `dlopen`s libX11 at run time). Without a manifest key such as `includes: ["native/x11"]`, the vendored copy's `#include <X11/…>` lines have to be rewritten to relative quoted paths. The first PR does that with a script kept in the package (reproducible from the upstream archives), and the manifest key is a tooling change (vpm + `velt/package`'s manifest type) for whoever owns it.
2. **macOS: Objective-C sources and frameworks for a `sources` library.** GLFW's Cocoa backend is `.m` files and links Cocoa, IOKit and CoreFoundation; a `sources` library can't name frameworks today (`sources` and `system` are exclusive), and building needs the macOS SDK (the design's `--macos-sdk`). Until then the macOS backend is (b): AppKit through `objc_msgSend` with `declare c`, which needs only the `system` framework path that exists.
3. **Windows: std's `ForeignLoop` relay** (step 9's open item). Until it lands, the Win32 backend can't wake the loop for timers.
4. Nothing in the scheduler: Linux needs only what #4605 provides.

## 5. Plan

1. **This PR (Linux, X11 through GLFW):** `packages/gui` with the toolkit-independent core (`App`, `Window`, `Event`, `Key`, the event queues) and the GLFW backend; tests run under Xvfb; `examples/apps/counter-window`.
   Tests (each with a break check): a window opens and reports its size; the loop is hosted by `ForeignLoop.run` and its wake works (a task on another worker finishes while the window is open and the loop is blocked in `glfwWaitEventsTimeout`); a timer fires while the window is open; input events reach Velt in order (synthetic X events sent to the window through Xlib from a test thread) and the handler awaits; `close` then clean shutdown (`App.run` resolves, `glfwTerminate`, no leak under `VELT_RT_DEBUG_ALLOC=1`).
2. Rendering (WebGPU or GL), text input/IME, cursors, multiple windows' focus.
3. macOS (native AppKit or GLFW once item 4.2 lands) and Windows (after the relay).

## Owner questions (all answered: the recommendations, 2026-12-13)

- **Q1. Name.** Recommendation: `packages/gui`, imported as `"gui"`; since #6262 `"velt/gui"`. Alternatives: `window`, `app`, `desktop`.
- **Q2. Backend.** Recommendation: (c) hybrid, starting with GLFW 3.4 bundled from sources; native backends later behind the same API. Alternative: SDL3 (more features, ~15x the code to vendor).
- **Q3. Main-thread isolation.** Recommendation: run-time checks (`isFirstThread()`) in every `App`/`Window` method, as step 9 decided for std; a compile-time non-transferable token later if the language gets one.
- **Q4. Vendoring.** Recommendation: vendor GLFW 3.4's sources (zlib license) and the X11 protocol/Xlib headers GLFW includes (MIT/X11 license) under `packages/gui/native/`, with a script that reproduces the tree from the upstream archives and records their checksums, as `packages/sqlite` records SQLite's.
- **Q5. Event handling model.** Recommendation: a pull API (`await win.next()`) in one task per window, which owns its state without shared mutation and can await; per-event concurrency is the program's choice (spawn). A callback API (`win.on("key", async e => …)`) later, on top.
- **Q6. Tooling gaps (§4.1, §4.2).** Recommendation: add `includes` to `native.c.<lib>`, and frameworks plus Objective-C for `sources` libraries on macOS, as separate tooling PRs; until then the package rewrites GLFW's includes and macOS waits.
- **Q7. Rendering.** Recommendation: WebGPU through wgpu-native's C API as the GPUI-style renderer (one API on Metal, DX12, Vulkan), shipped as a prebuilt library per target; GL only as a stopgap.

