import { defineApp } from 'sigx';
import { App } from './App';
import { createRouter, useRouter } from './router';

/** A fresh app per request, with a router at the request's URL. */
export function createApp(url: string) {
    const app = defineApp(<App />);
    app.defineProvide(useRouter, () => createRouter(url));
    return app;
}
