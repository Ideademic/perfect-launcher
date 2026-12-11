// Perfect Source Tool's window (source-tool.html). Only the m3e components it uses are imported.
import "material-symbols/rounded.css";
import "@m3e/web/theme";
import "@m3e/web/button";
import "@m3e/web/checkbox";
import "@m3e/web/icon-button";
import "@m3e/web/icon";
import "@m3e/web/loading-indicator";
import "@m3e/web/progress-indicator";
import "@m3e/web/heading";
import "@m3e/web/menu";
import "../app.css";
import "./tool.css";
import { mount } from "svelte";
import SourceTool from "./SourceTool.svelte";

export default mount(SourceTool, { target: document.getElementById("app")! });
