import { quietBrowser } from "./system";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./style.css";

quietBrowser();
createRoot(document.getElementById("root")!).render(<App />);
