import { StrictMode, lazy, Suspense } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App.tsx";
import "./i18n.ts";
import "./styles.css";

// The IDE offers its own context menus where they make sense.
document.addEventListener("contextmenu", (event) => event.preventDefault());

// Development builds show the component gallery at #/ui; production builds drop it.
const Gallery = import.meta.env.DEV ? lazy(() => import("@devforge/ui/gallery")) : undefined;

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      {Gallery && window.location.hash === "#/ui" ? (
        <Suspense>
          <Gallery />
        </Suspense>
      ) : (
        <App />
      )}
    </StrictMode>,
  );
}
