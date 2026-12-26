// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! OIDC provider configuration and role mapping.

use serde::{Deserialize, Serialize};

use crate::role::Role;

/// An external OIDC identity provider (Keycloak, Authentik, Authelia, etc.).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OidcProvider {
    /// Unique identifier (slug), chosen by the admin.
    pub id: String,
    /// Human-readable name shown on the login button.
    pub display_name: String,
    /// The issuer URL (e.g. `https://keycloak.example.com/realms/myrealm`).
    /// Used for OIDC Discovery (`/.well-known/openid-configuration`).
    pub issuer_url: String,
    /// The OAuth2 client_id registered at the provider.
    pub client_id: String,
    /// The OAuth2 client_secret. Stored sealed in auth.json.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
    /// Additional scopes beyond `openid`. Defaults to `["profile"]`.
    #[serde(default = "default_scopes")]
    pub scopes: Vec<String>,
    /// The claim name that carries group memberships (default: `groups`).
    #[serde(default = "default_groups_claim")]
    pub groups_claim: String,
    /// Optional role mapping from OIDC groups to JustDNS roles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_mapping: Option<RoleMapping>,
    /// Whether new users are created on first OIDC login.
    #[serde(default = "yes")]
    pub auto_create_users: bool,
    /// Whether this provider is active.
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// Maps OIDC group names to JustDNS roles.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleMapping {
    /// Groups whose members become Admin.
    #[serde(default)]
    pub admin_groups: Vec<String>,
    /// Groups whose members become Editor.
    #[serde(default)]
    pub editor_groups: Vec<String>,
    /// Groups whose members become Viewer.
    #[serde(default)]
    pub viewer_groups: Vec<String>,
    /// Role for users not matching any group.
    #[serde(default = "default_role")]
    pub default_role: Role,
}

impl RoleMapping {
    /// Resolve the highest matching role from the user's group list.
    pub fn resolve(&self, groups: &[String]) -> Role {
        for g in groups {
            if self.admin_groups.iter().any(|a| a == g) {
                return Role::Admin;
            }
        }
        for g in groups {
            if self.editor_groups.iter().any(|e| e == g) {
                return Role::Editor;
            }
        }
        for g in groups {
            if self.viewer_groups.iter().any(|v| v == g) {
                return Role::Viewer;
            }
        }
        self.default_role
    }
}

/// Public-facing provider info (no secrets) for the login page.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OidcProviderInfo {
    pub id: String,
    pub display_name: String,
}

impl OidcProviderInfo {
    pub fn from(p: &OidcProvider) -> Self {
        Self {
            id: p.id.clone(),
            display_name: p.display_name.clone(),
        }
    }
}

/// In-flight OIDC authorization state, stored server-side between redirect and
/// callback. Short-lived (10 min).
#[derive(Clone, Debug)]
pub struct OidcPending {
    pub provider_id: String,
    pub pkce_verifier: String,
    pub nonce: String,
    /// Absolute redirect URI sent at login, repeated unchanged in the token exchange.
    pub redirect_uri: String,
    pub created_at: std::time::Instant,
}

fn default_scopes() -> Vec<String> {
    vec!["profile".into()]
}

fn default_groups_claim() -> String {
    "groups".into()
}

fn default_role() -> Role {
    Role::Viewer
}

fn yes() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_mapping_picks_highest() {
        let mapping = RoleMapping {
            admin_groups: vec!["justdns-admins".into()],
            editor_groups: vec!["justdns-editors".into()],
            viewer_groups: vec![],
            default_role: Role::Viewer,
        };
        let groups = vec!["justdns-editors".into(), "justdns-admins".into()];
        assert_eq!(mapping.resolve(&groups), Role::Admin);

        let groups = vec!["justdns-editors".into()];
        assert_eq!(mapping.resolve(&groups), Role::Editor);

        let groups = vec!["other".into()];
        assert_eq!(mapping.resolve(&groups), Role::Viewer);
    }

    #[test]
    fn provider_roundtrips_json() {
        let provider = OidcProvider {
            id: "keycloak-1".into(),
            display_name: "Keycloak".into(),
            issuer_url: "https://kc.example.com/realms/test".into(),
            client_id: "justdns".into(),
            client_secret: Some("secret123".into()),
            scopes: vec!["profile".into(), "groups".into()],
            groups_claim: "groups".into(),
            role_mapping: Some(RoleMapping {
                admin_groups: vec!["admins".into()],
                editor_groups: vec![],
                viewer_groups: vec![],
                default_role: Role::Viewer,
            }),
            auto_create_users: true,
            enabled: true,
        };
        let json = serde_json::to_string(&provider).unwrap();
        let back: OidcProvider = serde_json::from_str(&json).unwrap();
        assert_eq!(back.id, "keycloak-1");
        assert_eq!(back.client_secret.as_deref(), Some("secret123"));
    }

    #[test]
    fn info_hides_secrets() {
        let provider = OidcProvider {
            id: "test".into(),
            display_name: "Test".into(),
            issuer_url: "https://example.com".into(),
            client_id: "app".into(),
            client_secret: Some("topsecret".into()),
            scopes: vec![],
            groups_claim: "groups".into(),
            role_mapping: None,
            auto_create_users: true,
            enabled: true,
        };
        let info = OidcProviderInfo::from(&provider);
        let json = serde_json::to_string(&info).unwrap();
        assert!(!json.contains("topsecret"));
        assert!(!json.contains("clientSecret"));
    }
}
