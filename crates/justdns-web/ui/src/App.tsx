import { Navigate, Route, Routes } from "react-router-dom";

import { Shell } from "./components/Shell";
import { AccessRequests } from "./pages/AccessRequests";
import { Account } from "./pages/Account";
import { AuditLog } from "./pages/AuditLog";
import { BlockedServices } from "./pages/BlockedServices";
import { Certificates } from "./pages/Certificates";
import { Clients } from "./pages/Clients";
import { ConditionalForwarding } from "./pages/ConditionalForwarding";
import { Dnssec } from "./pages/Dnssec";
import { HighAvailability } from "./pages/HighAvailability";
import { JustHome } from "./pages/JustHome";
import { JustHomeSettings } from "./pages/JustHomeSettings";
import { JustConnect } from "./pages/JustConnect";
import { JustPort } from "./pages/JustPort";
import { JustZone } from "./pages/JustZone";
import { JustAcme } from "./pages/JustAcme";
import { Lists } from "./pages/Lists";
import { Login } from "./pages/Login";
import { Logs } from "./pages/Logs";
import { NoAccess } from "./pages/NoAccess";
import { Overview } from "./pages/Overview";
import { Phishing } from "./pages/Phishing";
import { Privacy } from "./pages/Privacy";
import { Reports } from "./pages/Reports";
import { Rewrites } from "./pages/Rewrites";
import { ModulesPage, Settings } from "./pages/Settings";
import { SetupWizard } from "./pages/SetupWizard";
import { SystemLogs } from "./pages/SystemLogs";
import { PageAnalysis } from "./pages/PageAnalysis";
import { Users } from "./pages/Users";
import { Zeitplaene } from "./pages/Zeitplaene";
import { useAuth } from "./state/auth";
import { SettingsProvider } from "./state/settings";

export function App() {
  const { status, configured, authenticated, isAdmin } = useAuth();

  // Hold the whole UI back until we know whether a login is required, so the
  // dashboard never flashes before the gate decides.
  if (status === "loading") return null;

  // First run: no admin yet, so run the setup wizard. Otherwise require a login.
  if (!configured) return <SetupWizard />;
  if (!authenticated) return <Login />;

  // The settings only load once a login is in place, so their guarded fetch
  // never fires on the login screen.
  return (
    <SettingsProvider>
      <Shell>
        <Routes>
          <Route path="/" element={<Overview />} />
          <Route path="/protokoll" element={<Logs />} />
          <Route path="/dnssec" element={<Dnssec />} />
          <Route path="/phishing" element={<Phishing />} />
          <Route path="/geraete" element={<Clients />} />
          <Route path="/privatsphaere" element={<Privacy />} />
          <Route path="/listen" element={<Navigate to="/listen/url" replace />} />
          <Route path="/listen/eigene" element={<Navigate to="/listen/url" replace />} />
          <Route path="/listen/url" element={<Lists section="mine" />} />
          <Route path="/listen/fertige" element={<Lists section="presets" />} />
          <Route
            path="/dienste"
            element={isAdmin ? <BlockedServices /> : <NoAccess />}
          />
          <Route path="/zeitplaene" element={<Zeitplaene />} />
          <Route path="/rewrites" element={<Rewrites />} />
          <Route path="/conditional-forwarding" element={<ConditionalForwarding />} />
          <Route path="/justhome" element={<JustHome />} />
          <Route path="/justhome/:id" element={<JustHomeSettings />} />
          <Route path="/justport" element={<JustPort />} />
          <Route path="/justzone" element={<JustZone />} />
          <Route path="/justacme" element={<JustAcme />} />
          <Route path="/justconnect" element={<JustConnect />} />
          <Route path="/einstellungen" element={<Settings />} />
          <Route path="/module" element={isAdmin ? <ModulesPage /> : <NoAccess />} />
          <Route
            path="/zertifikate"
            element={isAdmin ? <Certificates /> : <NoAccess />}
          />
          <Route
            path="/freigaben"
            element={isAdmin ? <AccessRequests /> : <NoAccess />}
          />
          <Route path="/konto" element={<Account />} />
          {/* Admin-only areas: a non-admin following a deep link gets the
              no-access page (with their role), not a silent redirect. */}
          <Route path="/benutzer" element={isAdmin ? <Users /> : <NoAccess />} />
          <Route path="/audit" element={isAdmin ? <AuditLog /> : <NoAccess />} />
          <Route path="/system" element={isAdmin ? <SystemLogs /> : <NoAccess />} />
          <Route path="/system/page-analysis" element={isAdmin ? <PageAnalysis /> : <NoAccess />} />
          <Route path="/berichte" element={isAdmin ? <Reports /> : <NoAccess />} />
          <Route path="/ha" element={isAdmin ? <HighAvailability /> : <NoAccess />} />
          <Route path="*" element={<Navigate to="/" replace />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
      </Shell>
    </SettingsProvider>
  );
}
