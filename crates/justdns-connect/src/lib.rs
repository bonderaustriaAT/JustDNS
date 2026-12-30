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
pub mod rdp_session;
pub mod rights;
pub mod run_history;
pub mod scheduler;
pub mod script_runner;
pub mod secrets;
pub mod session;
pub mod sftp;
pub mod store;

pub use credentials::NewSecret;
pub use model::{Credential, CredentialKind, CronSchedule, Data, Folder, Grant, Host, HostProtocol, Script, ScriptParam, ScriptShell};
pub use rights::{Rights, can_own_private, folder_rights, host_rights};
pub use run_history::{RunHistory, ScriptRun};
pub use secrets::{Secret, SecretStore};
pub use store::{ConnectError, ConnectStore};
