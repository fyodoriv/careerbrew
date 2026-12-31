import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { ApiError, exercisePage, ExerciseStorageError, storageWarning } from "./api";
import { DesktopSignIn } from "./desktop/DesktopSignIn";
import { capturePanel } from "./desktop/panel";
import "./styles.css";

const root = document.getElementById("root")!;
if (window.location.pathname === "/exercises") {
  const warning = storageWarning();
  exercisePage().then((html) => {
    const page = new DOMParser().parseFromString(html, "text/html");
    if (warning) {
      const notice = page.createElement("p");
      notice.textContent = warning;
      page.querySelector("h1")?.after(notice);
    }
    document.documentElement.replaceWith(page.documentElement);
  }).catch((error: unknown) => {
    root.textContent = error instanceof ApiError || error instanceof ExerciseStorageError
      ? error.message : "This tab cannot save your sign-in. Allow browser storage and retry.";
    if (warning && !(error instanceof ExerciseStorageError)) root.append(" ", warning);
  });
} else {
  // Read before the router drops the hash state.
  const panel = capturePanel();
  createRoot(root).render(
    <StrictMode>
      {panel ? <DesktopSignIn><App /></DesktopSignIn> : <App />}
    </StrictMode>,
  );
}
