import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";

import "./styles/global.css";
import { App } from "./App";
import { AuthProvider } from "./state/auth";
import { I18nProvider } from "./lib/i18n";
import { startPeriodicAppUpdateCheck } from "./lib/swUpdate";
import { applySkin, applyTheme } from "./lib/theme";
import { installClientErrorHandlers } from "./lib/clientErrors";
import { ErrorBoundary } from "./components/ErrorBoundary";

applyTheme();
applySkin();
installClientErrorHandlers();

startPeriodicAppUpdateCheck();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <I18nProvider>
      <BrowserRouter>
        <ErrorBoundary>
          <AuthProvider>
            <App />
          </AuthProvider>
        </ErrorBoundary>
      </BrowserRouter>
    </I18nProvider>
  </StrictMode>,
);
