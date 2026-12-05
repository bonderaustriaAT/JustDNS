import { Component, type ErrorInfo, type ReactNode } from "react";

import { useI18n } from "../lib/i18n";
import { reportClientError } from "../lib/clientErrors";

function Fallback() {
  const { t } = useI18n();
  return (
    <div role="alert" style={{ padding: "2rem", maxWidth: "40rem", margin: "0 auto" }}>
      <h1>{t("errorBoundary.title")}</h1>
      <p>{t("errorBoundary.body")}</p>
      <button type="button" onClick={() => window.location.reload()}>
        {t("errorBoundary.reload")}
      </button>
    </div>
  );
}

interface State {
  failed: boolean;
}

/** Render crash: fallback page plus a report to the server journal. */
export class ErrorBoundary extends Component<{ children: ReactNode }, State> {
  state: State = { failed: false };

  static getDerivedStateFromError(): State {
    return { failed: true };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    reportClientError("render", `${error.name}: ${error.message}`, {
      stack: `${error.stack ?? ""}\n${info.componentStack ?? ""}`.trim(),
    });
  }

  render(): ReactNode {
    return this.state.failed ? <Fallback /> : this.props.children;
  }
}
