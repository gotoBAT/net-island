import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";
import { invoke } from "@tauri-apps/api/core";

const report = (msg: string) => invoke("js_log", { msg }).catch(() => {});
window.addEventListener("error", (e) => report(`${e.message} @ ${e.filename}:${e.lineno}`));
window.addEventListener("unhandledrejection", (e) => report(`unhandled: ${String(e.reason?.stack ?? e.reason)}`));

mount(App, { target: document.getElementById("app")! });
