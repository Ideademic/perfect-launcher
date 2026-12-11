import "material-symbols/rounded.css";
import "@m3e/web/theme";
import "@m3e/web/nav-rail";
import "@m3e/web/button";
import "@m3e/web/checkbox";
import "@m3e/web/icon-button";
import "@m3e/web/icon";
import "@m3e/web/loading-indicator";
import "@m3e/web/progress-indicator";
import "@m3e/web/heading";
import "@m3e/web/divider";
import "@m3e/web/menu";
import "./app.css";
import { mount } from "svelte";
import App from "./App.svelte";

export default mount(App, { target: document.getElementById("app")! });
