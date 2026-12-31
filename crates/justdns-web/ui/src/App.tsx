import { lazy, Suspense, type ComponentType, type ReactNode } from "react";
import { Navigate, Route, Routes, useLocation } from "react-router-dom";

import { ErrorBoundary } from "./components/ErrorBoundary";
import { Shell } from "./components/Shell";
import { Login } from "./pages/Login";
import { NoAccess } from "./pages/NoAccess";
import { Overview } from "./pages/Overview";
import { SetupWizard } from "./pages/SetupWizard";
import { NewYearSurprise } from "./components/NewYearSurprise";
import { useAuth } from "./state/auth";
import { SettingsProvider } from "./state/settings";

// Seiten erst beim Oeffnen laden, Start-Bundle klein.
const RELOAD_KEY = "justdns.chunkReload";

/** sessionStorage-Zugriff, gesperrter Speicher liefert undefined statt Ausnahme. */
function storage<T>(access: () => T): T | undefined {
  try {
    return access();
  } catch {
    return undefined;
  }
}

/** Lazy-Seite; fehlt der Chunk nach einem Update, einmal neu laden. */
function page<K extends string, M extends Record<K, ComponentType<any>>>(load: () => Promise<M>, name: K) {
  return lazy<M[K]>(async () => {
    try {
      const mod = await load();
      storage(() => sessionStorage.removeItem(RELOAD_KEY));
      return { default: mod[name] };
    } catch (error) {
      // Ohne Speicher kein Schutz vor Schleife: dann nicht neu laden.
      const marked = storage(() => sessionStorage.getItem(RELOAD_KEY));
      const stored =
        marked === null &&
        storage(() => {
          sessionStorage.setItem(RELOAD_KEY, "1");
          return true;
        });
      if (stored) {
        window.location.reload();
        return new Promise<never>(() => {});
      }
      throw error;
    }
  });
}
const Account = page(() => import("./pages/Account"), "Account");
const AuditLog = page(() => import("./pages/AuditLog"), "AuditLog");
const BlockedServices = page(() => import("./pages/BlockedServices"), "BlockedServices");
const Certificates = page(() => import("./pages/Certificates"), "Certificates");
const Clients = page(() => import("./pages/Clients"), "Clients");
const ConditionalForwarding = page(() => import("./pages/ConditionalForwarding"), "ConditionalForwarding");
const Dnssec = page(() => import("./pages/Dnssec"), "Dnssec");
const HighAvailability = page(() => import("./pages/HighAvailability"), "HighAvailability");
const JustHome = page(() => import("./pages/JustHome"), "JustHome");
const JustHomeSettings = page(() => import("./pages/JustHomeSettings"), "JustHomeSettings");
const JustConnect = page(() => import("./pages/JustConnect"), "JustConnect");
const JustPort = page(() => import("./pages/JustPort"), "JustPort");
const JustPortLog = page(() => import("./pages/JustPortLog"), "JustPortLog");
const JustZone = page(() => import("./pages/JustZone"), "JustZone");
const JustAcme = page(() => import("./pages/JustAcme"), "JustAcme");
const JustDhcp = page(() => import("./pages/JustDhcp"), "JustDhcp");
const JustGeo = page(() => import("./pages/JustGeo"), "JustGeo");
const JustSpeed = page(() => import("./pages/JustSpeed"), "JustSpeed");
const Lists = page(() => import("./pages/Lists"), "Lists");
const Logs = page(() => import("./pages/Logs"), "Logs");
const Phishing = page(() => import("./pages/Phishing"), "Phishing");
const Privacy = page(() => import("./pages/Privacy"), "Privacy");
const Reports = page(() => import("./pages/Reports"), "Reports");
const Rewrites = page(() => import("./pages/Rewrites"), "Rewrites");
const ModulesPage = page(() => import("./pages/Settings"), "ModulesPage");
const Settings = page(() => import("./pages/Settings"), "Settings");
const SystemLogs = page(() => import("./pages/SystemLogs"), "SystemLogs");
const Health = page(() => import("./pages/Health"), "Health");
const ImportPage = page(() => import("./pages/Import"), "Import");
const Stats = page(() => import("./pages/Stats"), "Stats");
const PageAnalysis = page(() => import("./pages/PageAnalysis"), "PageAnalysis");
const Users = page(() => import("./pages/Users"), "Users");
const Zeitplaene = page(() => import("./pages/Zeitplaene"), "Zeitplaene");

/** Frische Boundary je Seite: Absturz sperrt die Navigation nicht, App bleibt montiert. */
function PageBoundary({ children }: { children: ReactNode }) {
  const { pathname } = useLocation();
  return <ErrorBoundary key={pathname}>{children}</ErrorBoundary>;
}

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
      <NewYearSurprise />
      <Shell>
        <PageBoundary>
        <Suspense fallback={null}>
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
          <Route path="/justport/log" element={<JustPortLog />} />
          <Route path="/justzone" element={<JustZone />} />
          <Route path="/justacme" element={<JustAcme />} />
          <Route path="/justdhcp" element={<JustDhcp />} />
          <Route path="/justgeo" element={<JustGeo />} />
          <Route path="/justspeed" element={<JustSpeed />} />
          <Route path="/justconnect" element={<JustConnect />} />
          <Route path="/einstellungen" element={<Settings />} />
          <Route path="/module" element={isAdmin ? <ModulesPage /> : <NoAccess />} />
          <Route
            path="/zertifikate"
            element={isAdmin ? <Certificates /> : <NoAccess />}
          />
          <Route path="/konto" element={<Account />} />
          {/* Admin-only areas: a non-admin following a deep link gets the
              no-access page (with their role), not a silent redirect. */}
          <Route path="/benutzer" element={isAdmin ? <Users /> : <NoAccess />} />
          <Route path="/audit" element={isAdmin ? <AuditLog /> : <NoAccess />} />
          <Route path="/uebernahme" element={isAdmin ? <ImportPage /> : <NoAccess />} />
          <Route path="/system" element={isAdmin ? <SystemLogs /> : <NoAccess />} />
          <Route path="/system/page-analysis" element={isAdmin ? <PageAnalysis /> : <NoAccess />} />
          <Route path="/statistik" element={<Stats />} />
          <Route path="/berichte" element={isAdmin ? <Reports /> : <NoAccess />} />
          <Route path="/zustand" element={isAdmin ? <Health /> : <NoAccess />} />
          <Route path="/ha" element={isAdmin ? <HighAvailability /> : <NoAccess />} />
          <Route path="*" element={<Navigate to="/" replace />} />
          <Route path="*" element={<Navigate to="/" replace />} />
        </Routes>
        </Suspense>
        </PageBoundary>
      </Shell>
    </SettingsProvider>
  );
}
