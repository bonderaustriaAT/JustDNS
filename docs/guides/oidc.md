# OIDC sign-in

JustDNS supports signing in through external identity providers
(Keycloak, Authentik, Authelia, Google Workspace, etc.) via OpenID Connect.

## Prerequisites

- At least one local administrator must exist.
  OIDC can only be enabled after that.
- The local admin account always remains accessible, even when
  the OIDC provider is offline.

## Setting up a provider

1. In the dashboard, open the **OIDC providers** section under **Users**.
2. Click **+ Add provider**.
3. Fill in the fields:
   - **Provider ID**: A unique short name (e.g. `keycloak-1`).
   - **Display name**: Shown as the button text on the login page.
   - **Issuer URL**: The OpenID Connect issuer URL of the provider
     (e.g. `https://keycloak.example.com/realms/myrealm`).
   - **Client ID** and **Client secret**: From the provider configuration.
   - **Scopes**: Comma-separated, default is `profile, groups`.
   - **Groups claim**: Name of the JWT claim containing group names
     (default: `groups`).
   - **Create users automatically**: Creates a JustDNS account
     on the first OIDC login.
   - **Enabled**: Only enabled providers appear on the login page.
4. Click **Save**.

## Role mapping

OIDC users can receive their role in two ways:

- **Manual**: A local admin assigns the role in the dashboard.
- **Automatic (Mapped)**: The role is derived from the OIDC groups
  on every sign-in. The highest matching role wins.

Group mapping is configured in the provider settings
(admin groups, editor groups, viewer groups, default role).

## Login flow

1. The login page shows buttons for each enabled OIDC provider
   below the password form.
2. Clicking a button redirects to the provider (PKCE-secured
   authorization code flow).
3. After successful authentication at the provider, the user is
   redirected back to JustDNS and logged in automatically.

## HA cluster

OIDC provider settings are automatically synchronised between HA nodes.
In-flight state (ongoing logins) is node-local: a callback must hit the
same node as the original login redirect.

## Security notes

- The local admin account cannot be deleted or demoted via OIDC.
- Local sign-in always remains available when OIDC is down.
- Client secrets are stored encrypted.
- The authorization code flow uses PKCE (S256) and nonce validation.
