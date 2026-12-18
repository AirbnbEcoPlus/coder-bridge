import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import "@fontsource-variable/roboto-flex";

import App from "./App";
import "./styles.css";

const container = document.getElementById("root");
if (!container) {
  throw new Error("élément #root introuvable");
}

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
