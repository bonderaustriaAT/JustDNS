# OIDC-Anmeldung

JustDNS unterstuetzt die Anmeldung ueber externe Identitaetsprovider
(Keycloak, Authentik, Authelia, Google Workspace u. a.) per OpenID Connect.

## Voraussetzungen

- Mindestens ein lokaler Administrator muss eingerichtet sein.
  OIDC kann erst danach aktiviert werden.
- Der lokale Admin-Account bleibt immer erreichbar, auch wenn der
  OIDC-Provider offline ist.

## Provider einrichten

1. Im Dashboard unter **Benutzer** den Abschnitt **OIDC-Provider** oeffnen.
2. **+ Provider hinzufuegen** klicken.
3. Felder ausfuellen:
   - **Provider-ID**: Eindeutiger Kurzname (z. B. `keycloak-1`).
   - **Anzeigename**: Wird auf der Login-Seite als Button-Text gezeigt.
   - **Issuer-URL**: Die OpenID-Connect-Issuer-URL des Providers
     (z. B. `https://keycloak.example.com/realms/myrealm`).
   - **Client-ID** und **Client-Secret**: Aus der Provider-Konfiguration.
   - **Scopes**: Kommagetrennt, Standard ist `profile, groups`.
   - **Gruppen-Claim**: Name des JWT-Claims mit den Gruppennamen
     (Standard: `groups`).
   - **Benutzer automatisch anlegen**: Legt beim ersten OIDC-Login
     automatisch ein JustDNS-Konto an.
   - **Aktiviert**: Nur aktivierte Provider erscheinen auf der Login-Seite.
4. **Speichern**.

## Rollen-Mapping

OIDC-Benutzer koennen ihre Rolle auf zwei Arten erhalten:

- **Manuell**: Ein lokaler Admin weist die Rolle im Dashboard zu.
- **Automatisch (Mapped)**: Die Rolle wird bei jeder Anmeldung aus den
  OIDC-Gruppen abgeleitet. Die hoechste passende Rolle gewinnt.

Das Gruppen-Mapping wird in der Provider-Konfiguration festgelegt
(Admin-Gruppen, Editor-Gruppen, Viewer-Gruppen, Standard-Rolle).

## Login-Ablauf

1. Die Login-Seite zeigt unter dem Passwort-Formular Buttons fuer jeden
   aktivierten OIDC-Provider.
2. Klick auf einen Button leitet zum Provider weiter (PKCE-gesicherter
   Authorization-Code-Flow).
3. Nach erfolgreicher Anmeldung beim Provider wird der Benutzer
   zurueck zu JustDNS geleitet und automatisch eingeloggt.

## HA-Cluster

OIDC-Provider-Einstellungen werden automatisch zwischen HA-Nodes
synchronisiert. Der In-Flight-State (laufende Anmeldungen) ist
Node-lokal — ein Callback muss denselben Node treffen wie der
urspruengliche Login-Redirect.

## Sicherheitshinweise

- Der lokale Admin-Account kann nicht ueber OIDC geloescht oder
  herabgestuft werden.
- Bei OIDC-Ausfall bleibt die lokale Anmeldung immer verfuegbar.
- Client-Secrets werden verschluesselt gespeichert.
- Der Authorization-Code-Flow nutzt PKCE (S256) und Nonce-Validierung.
