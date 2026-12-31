import { hydrate } from "ui";
import { App } from "../src/App";
import { Router, router } from "../src/router";

const here = new Router();
here.path.value = location.pathname;
here.onGo = (path) => history.pushState(null, "", path);
addEventListener("popstate", () => (here.path.value = location.pathname));

hydrate(() => <App />, document.getElementById("app")!, (cx) => cx.provide(router, here));
