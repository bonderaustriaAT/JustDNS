import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter, useLocation } from "react-router-dom";
import type { ReactNode } from "react";

import "./styles/global.css";
import { App } from "./App";
import { AuthProvider } from "./state/auth";
import { I18nProvider } from "./lib/i18n";
import { startPeriodicAppUpdateCheck } from "./lib/swUpdate";
import { applyTheme } from "./lib/theme";
import { installClientErrorHandlers } from "./lib/clientErrors";
import { ErrorBoundary } from "./components/ErrorBoundary";

applyTheme();
installClientErrorHandlers();

/** Fresh boundary per page: a crash does not lock the navigation. */
function PageBoundary({ children }: { children: ReactNode }) {
  const { pathname } = useLocation();
  return <ErrorBoundary key={pathname}>{children}</ErrorBoundary>;
}
startPeriodicAppUpdateCheck();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <I18nProvider>
      <BrowserRouter>
        <PageBoundary>
          <AuthProvider>
            <App />
          </AuthProvider>
        </PageBoundary>
      </BrowserRouter>
    </I18nProvider>
  </StrictMode>,
);
