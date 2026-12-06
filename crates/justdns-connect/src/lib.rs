// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! JustConnect: SSH sessions to home devices, opened in the browser.
//!
//! * [`model`]: folders, hosts, credential metadata, grants.
//! * [`rights`]: what a JustDNS user may do with a host or folder.
//! * [`store`]: the `justconnect.json` file.
//! * [`secrets`]: keys and passwords, sealed in `justconnect-secrets.json`.
//! * [`keys`]: import and generate SSH keys.
//! * [`credentials`]: create, replace, delete credentials across both files.

pub mod credentials;
pub mod keys;
pub mod model;
pub mod rights;
pub mod secrets;
pub mod session;
pub mod store;

pub use credentials::NewSecret;
pub use model::{Credential, CredentialKind, Data, Folder, Grant, Host};
pub use rights::{Rights, can_own_private, folder_rights, host_rights};
pub use secrets::{Secret, SecretStore};
pub use store::{ConnectError, ConnectStore};
