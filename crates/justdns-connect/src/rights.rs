// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Rights of a JustDNS user on hosts and folders.
//!
//! * Portal: nothing.
//! * Admin: everything on shared hosts.
//! * Viewer, Editor: only what a grant gives (host grants replace folder grants).
//! * Private host: only its owner, admins included.

use justdns_auth::Role;
use serde::Serialize;

use crate::model::{Folder, Grant, Host};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rights {
    /// Open a session.
    pub connect: bool,
    /// Connect with the stored credential without seeing it.
    pub use_credential: bool,
    /// Change the host, its folder entry and credentials.
    pub manage: bool,
}

impl Rights {
    pub const NONE: Rights = Rights {
        connect: false,
        use_credential: false,
        manage: false,
    };
    pub const ALL: Rights = Rights {
        connect: true,
        use_credential: true,
        manage: true,
    };

    /// Whether the user sees the host at all.
    pub fn visible(self) -> bool {
        self.connect || self.manage
    }

    fn from_grant(grant: &Grant) -> Self {
        let g = grant.clone().normalised();
        Rights {
            connect: g.connect,
            use_credential: g.use_credential,
            manage: g.manage,
        }
    }
}

fn granted(grants: &[Grant], user: &str) -> Rights {
    grants
        .iter()
        .find(|g| g.user == user)
        .map(Rights::from_grant)
        .unwrap_or(Rights::NONE)
}

/// Rights on a folder (creating hosts in it, its grants as a default).
pub fn folder_rights(folder: &Folder, user: &str, role: Role) -> Rights {
    match role {
        Role::Portal => Rights::NONE,
        Role::Admin => Rights::ALL,
        Role::Viewer | Role::Editor => granted(&folder.grants, user),
    }
}

/// Rights on one host. `folder` is the host's folder, if shared.
pub fn host_rights(host: &Host, folder: Option<&Folder>, user: &str, role: Role) -> Rights {
    if role == Role::Portal {
        return Rights::NONE;
    }
    if let Some(owner) = &host.owner {
        if owner != user {
            return Rights::NONE;
        }
        return if can_own_private(role) {
            Rights::ALL
        } else {
            Rights {
                manage: false,
                ..Rights::ALL
            }
        };
    }
    if role == Role::Admin {
        return Rights::ALL;
    }
    match (&host.grants, folder) {
        (Some(grants), _) => granted(grants, user),
        (None, Some(folder)) => granted(&folder.grants, user),
        (None, None) => Rights::NONE,
    }
}

/// Whether the role may create private hosts and credentials.
pub fn can_own_private(role: Role) -> bool {
    role.at_least(Role::Editor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::sample;

    fn rights(user: &str, role: Role, host: &str) -> Rights {
        let data = sample();
        let host = data.host(host).unwrap();
        let folder = host.folder.as_deref().and_then(|f| data.folder(f));
        host_rights(host, folder, user, role)
    }

    #[test]
    fn admin_all_on_shared_nothing_on_private() {
        assert_eq!(rights("justin", Role::Admin, "h1"), Rights::ALL);
        assert_eq!(rights("justin", Role::Admin, "h2"), Rights::NONE);
    }

    #[test]
    fn portal_never() {
        assert_eq!(rights("marco", Role::Portal, "h1"), Rights::NONE);
        assert_eq!(rights("sabine", Role::Portal, "h2"), Rights::NONE);
    }

    #[test]
    fn folder_grant_applies() {
        let r = rights("marco", Role::Viewer, "h1");
        assert!(r.connect && !r.use_credential && !r.manage);
        assert_eq!(rights("other", Role::Editor, "h1"), Rights::NONE);
    }

    #[test]
    fn host_grants_replace_folder() {
        let mut data = sample();
        data.hosts[0].grants = Some(vec![Grant {
            user: "other".into(),
            manage: true,
            ..Default::default()
        }]);
        let host = data.host("h1").unwrap();
        let folder = data.folder("f1");
        assert_eq!(
            host_rights(host, folder, "marco", Role::Editor),
            Rights::NONE
        );
        assert_eq!(
            host_rights(host, folder, "other", Role::Viewer),
            Rights::ALL
        );
    }

    #[test]
    fn private_owner_only() {
        assert_eq!(rights("sabine", Role::Editor, "h2"), Rights::ALL);
        let downgraded = rights("sabine", Role::Viewer, "h2");
        assert!(downgraded.connect && !downgraded.manage);
        assert_eq!(rights("marco", Role::Editor, "h2"), Rights::NONE);
    }

    #[test]
    fn private_creation() {
        assert!(can_own_private(Role::Editor));
        assert!(can_own_private(Role::Admin));
        assert!(!can_own_private(Role::Viewer));
        assert!(!can_own_private(Role::Portal));
    }

    #[test]
    fn folder_rights_by_role() {
        let data = sample();
        let f = &data.folders[0];
        assert_eq!(folder_rights(f, "x", Role::Admin), Rights::ALL);
        assert_eq!(folder_rights(f, "marco", Role::Portal), Rights::NONE);
        assert!(folder_rights(f, "marco", Role::Viewer).connect);
    }
}
