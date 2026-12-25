import React from "react";
import ReactDOM from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import SimApp from "./SimApp";

const root = ReactDOM.createRoot(document.getElementById("root") as HTMLElement);

async function mount() {
  const mode = await invoke<string>("launch_mode").catch(() => "sim");
  const App = mode === "legacy" ? (await import("./App")).default : SimApp;
  root.render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
}

void mount();
