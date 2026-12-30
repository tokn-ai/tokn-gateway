import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./theme.css";
import "./style.css";
import "./components/shell.css";
if (import.meta.env.MODE === "control")
  document.documentElement.dataset.host = "browser";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
