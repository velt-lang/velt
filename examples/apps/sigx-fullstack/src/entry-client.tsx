import { defineApp } from "sigx";
import { ssrClientPlugin } from "@sigx/server-renderer/client";
import { App } from "./App";
import { createRouter, useRouter } from "./router";

// The browser side: the same App, hydrated over the HTML the server rendered. useData results the
// server streamed (__SIGX_ASYNC__) are restored without calling the server functions again.
const app = defineApp(<App />);
app.defineProvide(useRouter, () => createRouter(window.location.pathname));
app.use(ssrClientPlugin).hydrate!("#app");
