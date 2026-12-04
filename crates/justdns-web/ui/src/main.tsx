import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";

import "./styles/global.css";
import { App } from "./App";
import { AuthProvider } from "./state/auth";
import { I18nProvider } from "./lib/i18n";
import { startPeriodicAppUpdateCheck } from "./lib/swUpdate";
import { applyTheme } from "./lib/theme";

applyTheme();
startPeriodicAppUpdateCheck();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <I18nProvider>
      <BrowserRouter>
        <AuthProvider>
          <App />
        </AuthProvider>
      </BrowserRouter>
    </I18nProvider>
  </StrictMode>,
);
