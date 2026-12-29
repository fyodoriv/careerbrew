import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { exercisePage } from "./api";
import "./styles.css";

const root = document.getElementById("root")!;
if (window.location.pathname === "/exercises") {
  exercisePage().then((html) => {
    const page = new DOMParser().parseFromString(html, "text/html");
    document.documentElement.replaceWith(page.documentElement);
  }).catch(() => {
    root.textContent = "Cannot open exercises. Run careerbrew open and reload this page.";
  });
} else {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
