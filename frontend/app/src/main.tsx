import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App.tsx";
import "./i18n.ts";
import "./styles.css";

// The IDE offers its own context menus where they make sense.
document.addEventListener("contextmenu", (event) => event.preventDefault());

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
