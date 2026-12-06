// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Scheduled off-box backups: JustDNS itself connects to an SMB share and drops a
//! password-encrypted copy of the whole configuration there on a fixed interval,
//! keeping the newest few. Everything runs in userspace without mounting anything
//! (the container is unprivileged): SMB shells out to `smbclient`, NFS talks to
//! the server in-process through libnfs (behind the `nfs` build feature).
//!
//! The backup artefact is the very same one the manual download produces
//! ([`crate::build_backup`] + `seal_backup`), so there is only one backup format;
//! the share credentials and the backup password are write-only secrets that
//! travel across the cluster sealed, inside [`justdns_config::Settings`].

use std::io::{Read as _, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use justdns_config::{BackupProtocol, BackupSync};
use tracing::{info, warn};

#[cfg(feature = "nfs")]
use libnfs::Nfs;
#[cfg(feature = "nfs")]
use nix::fcntl::OFlag;
#[cfg(feature = "nfs")]
use nix::sys::stat::Mode;
#[cfg(feature = "nfs")]
use std::io::Read;

use crate::AppState;

/// File-name prefix and suffix of a scheduled backup on the share. The date in the
/// middle keeps the names chronologically sortable, which is what [`prune`] relies
/// on to drop the oldest.
const BACKUP_PREFIX: &str = "justdns-backup-";
const BACKUP_SUFFIX: &str = ".jdbak";
/// Suffix of an upload in progress; renamed to the final name once complete.
const PART_SUFFIX: &str = ".part";

/// Kill an smbclient run that has not finished after this long.
const SMB_TIMEOUT: Duration = Duration::from_secs(600);
/// Most bytes kept from one smbclient output stream.
const SMB_OUTPUT_CAP: u64 = 1 << 20;

/// First retry after a failed scheduled backup; doubles per failure, never past
/// the configured interval.
const RETRY_BASE_MS: u64 = 30 * 60 * 1000;

/// How often the scheduler wakes to check whether a backup is due. The actual
/// cadence is the configured `interval_hours`; this only bounds how late a run can
/// be. Kept well under an hour so a short interval is still honoured.
const SCHEDULER_TICK: Duration = Duration::from_secs(600);

/// A place the scheduler can put a backup, list what is already there and delete
/// old ones. Implemented per protocol; every method works without mounting.
trait BackupTransport {
    /// Upload the local file at `local` as `name` (a bare file name) into the
    /// configured folder. The caller stages the bytes to disk first so the
    /// transport can stream from the file instead of holding them in memory.
    fn put(&self, name: &str, local: &Path) -> Result<(), String>;
    /// The backup files already in the folder (names only).
    fn list(&self) -> Result<Vec<String>, String>;
    /// Delete one file by name.
    fn delete(&self, name: &str) -> Result<(), String>;
    /// Rename one file in the folder.
    fn rename(&self, from: &str, to: &str) -> Result<(), String>;
    /// The size of one file in bytes, or `None` when it is not there.
    fn size(&self, name: &str) -> Result<Option<u64>, String>;
}

/// SMB/CIFS transport: shells out to `smbclient`, so nothing is mounted and no
/// elevated privilege is needed. The credentials ride in a short-lived
/// owner-only file passed with `-A` (never on the command line, where a
/// process listing would show them), and any error is scrubbed of the secret.
struct SmbTransport {
    host: String,
    share: String,
    path: String,
    username: String,
    password: String,
    domain: String,
}

impl SmbTransport {
    /// The `//host/share` service string smbclient takes as its first argument.
    fn service(&self) -> String {
        format!(
            "//{}/{}",
            self.host.trim_matches('/'),
            self.share.trim_matches('/')
        )
    }

    /// The common smbclient arguments: the service, authentication (an `-A`
    /// credentials file, or `-N` for a guest share), an optional workgroup,
    /// and the starting directory.
    fn base_args(&self, auth_file: Option<&Path>) -> Vec<String> {
        let mut args = vec![self.service()];
        match auth_file {
            Some(file) => {
                args.push("-A".to_owned());
                args.push(file.to_string_lossy().into_owned());
            }
            None => args.push("-N".to_owned()),
        }
        if !self.domain.is_empty() {
            args.push("-W".to_owned());
            args.push(self.domain.clone());
        }
        let dir = self.path.trim_matches('/');
        if !dir.is_empty() {
            args.push("-D".to_owned());
            args.push(dir.to_owned());
        }
        args
    }

    /// Write the share credentials to a fresh file for one smbclient run, or
    /// `None` for a guest share (which signs in anonymously and carries no
    /// secret). Owner-only permissions where the platform has them; the file
    /// is deleted by the caller once the run ends.
    fn write_auth_file(&self) -> Result<Option<PathBuf>, String> {
        if self.username.is_empty() {
            return Ok(None);
        }
        let mut path = std::env::temp_dir();
        path.push(format!(
            "justdns-smb-auth-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let mut body = format!("username = {}\npassword = {}", self.username, self.password);
        if !self.domain.is_empty() {
            body.push_str(&format!("\ndomain = {}", self.domain));
        }
        // Created owner-only from the start (no world-readable window).
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options
            .open(&path)
            .and_then(|mut file| file.write_all(body.as_bytes()))
            .map_err(|error| {
                let _ = std::fs::remove_file(&path);
                scrub(
                    &format!("Anmeldedatei nicht schreibbar: {error}"),
                    &self.password,
                )
            })?;
        Ok(Some(path))
    }

    /// Run one smbclient `-c` command and return its stdout, or a scrubbed error.
    /// smbclient can exit 0 although a `-c` command failed, so any `NT_STATUS_`
    /// line in the output also counts as failure, except the codes in `tolerate`.
    /// A run past [`SMB_TIMEOUT`] is killed.
    fn run(&self, command: &str, tolerate: &[&str]) -> Result<String, String> {
        let auth_file = self.write_auth_file()?;
        let mut args = self.base_args(auth_file.as_deref());
        args.push("-c".to_owned());
        args.push(command.to_owned());
        let mut cmd = Command::new("smbclient");
        cmd.args(&args);
        let ran = run_with_timeout(&mut cmd, SMB_TIMEOUT);
        if let Some(file) = &auth_file {
            let _ = std::fs::remove_file(file);
        }
        let (status, stdout, stderr) =
            ran.map_err(|error| scrub(&format!("smbclient: {error}"), &self.password))?;
        let stdout = String::from_utf8_lossy(&stdout).into_owned();
        let stderr = String::from_utf8_lossy(&stderr).into_owned();
        if status.success() {
            return match nt_status_failure(&stdout, &stderr, tolerate) {
                Some(line) => Err(scrub(&line, &self.password)),
                None => Ok(stdout),
            };
        }
        let detail = {
            let err = stderr.trim();
            if err.is_empty() { stdout.trim() } else { err }
        };
        let detail = if detail.is_empty() {
            format!("smbclient endete mit {status}")
        } else {
            detail.to_owned()
        };
        Err(scrub(&detail, &self.password))
    }
}

/// The first `NT_STATUS_` line in smbclient's output whose code is not tolerated.
fn nt_status_failure(stdout: &str, stderr: &str, tolerate: &[&str]) -> Option<String> {
    stderr
        .lines()
        .chain(stdout.lines())
        .find(|line| {
            line.contains("NT_STATUS_") && !tolerate.iter().any(|code| line.contains(code))
        })
        .map(|line| line.trim().to_owned())
}

/// Run `cmd` with captured output, killing it after `timeout`. Returns the exit
/// status and the (capped) stdout and stderr.
fn run_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>), String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("konnte nicht gestartet werden: {error}"))?;
    // Drain both pipes on their own threads so a chatty child never blocks.
    let drain = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(pipe) = pipe {
                let mut pipe = pipe.take(SMB_OUTPUT_CAP);
                let _ = pipe.read_to_end(&mut buf);
                // Keep draining past the cap so the child is not blocked.
                let _ = std::io::copy(&mut pipe.into_inner(), &mut std::io::sink());
            }
            buf
        })
    };
    let out = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );
    let err = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
    );
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!(
                    "Zeit\u{fc}berschreitung nach {} s, abgebrochen",
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("Warten fehlgeschlagen: {error}"));
            }
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    status.map(|status| (status, stdout, stderr))
}

impl BackupTransport for SmbTransport {
    fn put(&self, name: &str, local: &Path) -> Result<(), String> {
        let local = local.to_string_lossy().replace('\\', "/");
        self.run(&format!("put \"{local}\" \"{name}\""), &[])
            .map(|_| ())
    }

    fn list(&self) -> Result<Vec<String>, String> {
        // An empty match is not an error.
        let out = self.run("ls", &["NT_STATUS_NO_SUCH_FILE"])?;
        Ok(out
            .split_whitespace()
            .filter(|token| is_backup_entry(token))
            .map(str::to_owned)
            .collect())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        self.run(&format!("del \"{name}\""), &[]).map(|_| ())
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        self.run(&format!("rename \"{from}\" \"{to}\""), &[])
            .map(|_| ())
    }

    fn size(&self, name: &str) -> Result<Option<u64>, String> {
        let out = self.run(
            &format!("ls \"{name}\""),
            &["NT_STATUS_NO_SUCH_FILE", "NT_STATUS_OBJECT_NAME_NOT_FOUND"],
        )?;
        Ok(smb_ls_size(&out, name))
    }
}

/// The size column of `name`'s row in smbclient `ls` output
/// (`  name   A   1234  Sat Nov 29 03:00:00 2026`).
fn smb_ls_size(out: &str, name: &str) -> Option<u64> {
    out.lines().find_map(|line| {
        let mut tokens = line.split_whitespace();
        if tokens.next()? != name {
            return None;
        }
        tokens.find_map(|token| token.parse::<u64>().ok())
    })
}

/// A finished backup or an upload left in progress.
fn is_backup_entry(name: &str) -> bool {
    name.starts_with(BACKUP_PREFIX)
        && (name.ends_with(BACKUP_SUFFIX)
            || name.ends_with(&format!("{BACKUP_SUFFIX}{PART_SUFFIX}")))
}

/// NFS transport: talks to the NFS server in-process via libnfs, so nothing is
/// mounted and no privilege is needed. `share` is the export path (e.g.
/// `/volume1/backups`), `path` an optional subfolder inside it. A fresh context
/// is opened per operation, mirroring the stateless SMB shell-outs. Compiled only
/// with the `nfs` feature; otherwise [`transport_for`] returns a clear error.
#[cfg(feature = "nfs")]
struct NfsTransport {
    host: String,
    export: String,
    path: String,
}

#[cfg(feature = "nfs")]
impl NfsTransport {
    /// Connect and mount the export, ready for one file operation.
    fn mount(&self) -> Result<Nfs, String> {
        let nfs = Nfs::new().map_err(|error| format!("NFS-Kontext: {error}"))?;
        nfs.mount(&self.host, &self.export).map_err(|error| {
            format!(
                "NFS-Mount {}:{} fehlgeschlagen: {error}",
                self.host, self.export
            )
        })?;
        Ok(nfs)
    }

    /// The export-relative directory the backups live in (`/` or `/subfolder`).
    fn dir(&self) -> String {
        let sub = self.path.trim_matches('/');
        if sub.is_empty() {
            "/".to_owned()
        } else {
            format!("/{sub}")
        }
    }

    /// The export-relative path of one backup file.
    fn file_path(&self, name: &str) -> String {
        let sub = self.path.trim_matches('/');
        if sub.is_empty() {
            format!("/{name}")
        } else {
            format!("/{sub}/{name}")
        }
    }
}

#[cfg(feature = "nfs")]
impl BackupTransport for NfsTransport {
    fn put(&self, name: &str, local: &Path) -> Result<(), String> {
        let mut src = std::fs::File::open(local)
            .map_err(|error| format!("NFS: Quelldatei nicht lesbar: {error}"))?;
        let mut nfs = self.mount()?;
        let file = nfs
            .create(
                Path::new(&self.file_path(name)),
                // O_WRONLY so the handle is writable (nfs_create does not force an
                // access mode), O_TRUNC to overwrite a same-named leftover.
                OFlag::O_WRONLY | OFlag::O_TRUNC,
                Mode::from_bits_truncate(0o644),
            )
            .map_err(|error| format!("NFS: {name} lie\u{df} sich nicht anlegen: {error}"))?;
        // Stream the file in 1 MiB chunks so a large backup is never held in memory
        // as a whole; a full in-memory copy on a tight node can push the resolver
        // into OOM.
        let mut buf = vec![0u8; 1 << 20];
        let mut offset = 0u64;
        loop {
            let read = src
                .read(&mut buf)
                .map_err(|error| format!("NFS: Lesen der Quelldatei fehlgeschlagen: {error}"))?;
            if read == 0 {
                break;
            }
            // pwrite may write fewer bytes than asked, so advance until all are out.
            let mut written = 0usize;
            while written < read {
                let n = file
                    .pwrite(&buf[written..read], offset + written as u64)
                    .map_err(|error| format!("NFS: Schreiben fehlgeschlagen: {error}"))?;
                if n <= 0 {
                    return Err("NFS: Schreiben lieferte keine Bytes".to_owned());
                }
                written += n as usize;
            }
            offset += read as u64;
        }
        Ok(())
    }

    fn list(&self) -> Result<Vec<String>, String> {
        let mut nfs = self.mount()?;
        let dir = nfs
            .opendir(Path::new(&self.dir()))
            .map_err(|error| format!("NFS: Ordner lie\u{df} sich nicht lesen: {error}"))?;
        let mut names = Vec::new();
        for entry in dir {
            let entry = entry.map_err(|error| format!("NFS: Eintrag unlesbar: {error}"))?;
            if let Some(file) = entry.path.file_name().and_then(|s| s.to_str()) {
                if is_backup_entry(file) {
                    names.push(file.to_owned());
                }
            }
        }
        Ok(names)
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        let nfs = self.mount()?;
        nfs.unlink(Path::new(&self.file_path(name)))
            .map_err(|error| format!("NFS: {name} lie\u{df} sich nicht l\u{f6}schen: {error}"))
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        let nfs = self.mount()?;
        nfs.rename(
            Path::new(&self.file_path(from)),
            Path::new(&self.file_path(to)),
        )
        .map_err(|error| format!("NFS: {from} lie\u{df} sich nicht umbenennen: {error}"))
    }

    fn size(&self, name: &str) -> Result<Option<u64>, String> {
        let nfs = self.mount()?;
        match nfs.stat64(Path::new(&self.file_path(name))) {
            Ok(stat) => Ok(Some(stat.nfs_size)),
            // A missing file reads as "not there", not as a transport error.
            Err(_) if !self.list()?.iter().any(|entry| entry == name) => Ok(None),
            Err(error) => Err(format!("NFS: {name} nicht lesbar: {error}")),
        }
    }
}

/// Remove `secret` from `text` so a password can never reach a log or an error
/// shown in the UI. A no-op when the secret is empty.
fn scrub(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_owned()
    } else {
        text.replace(secret, "***")
    }
}

/// A unique temp path for the local copy smbclient uploads, so two runs never
/// collide on the same file.
fn unique_temp_path(name: &str) -> PathBuf {
    let mut path = std::env::temp_dir();
    path.push(format!("jdbak-{}-{}", crate::now_ms(), name));
    path
}

/// The transport for a configuration, or an error when it is not usable yet.
fn transport_for(cfg: &BackupSync) -> Result<Box<dyn BackupTransport>, String> {
    match cfg.protocol {
        BackupProtocol::Smb => Ok(Box::new(SmbTransport {
            host: cfg.host.trim().to_owned(),
            share: cfg.share.trim().to_owned(),
            path: cfg.path.trim().to_owned(),
            username: cfg.username.clone(),
            password: cfg.password.clone(),
            domain: cfg.domain.trim().to_owned(),
        })),
        BackupProtocol::Nfs => nfs_transport(cfg),
    }
}

/// The NFS transport, when the `nfs` feature is compiled in.
#[cfg(feature = "nfs")]
fn nfs_transport(cfg: &BackupSync) -> Result<Box<dyn BackupTransport>, String> {
    Ok(Box::new(NfsTransport {
        host: cfg.host.trim().to_owned(),
        export: cfg.share.trim().to_owned(),
        path: cfg.path.trim().to_owned(),
    }))
}

/// Without the `nfs` feature the binding is not linked, so NFS is unavailable and
/// the caller gets a clear error instead.
#[cfg(not(feature = "nfs"))]
fn nfs_transport(_cfg: &BackupSync) -> Result<Box<dyn BackupTransport>, String> {
    Err(NFS_UNAVAILABLE.to_owned())
}

/// NFS transport compiled in.
pub const NFS_AVAILABLE: bool = cfg!(feature = "nfs");

/// Error without NFS transport (arm64 / Raspberry Pi).
pub const NFS_UNAVAILABLE: &str =
    "NFS ist in dieser Version nicht enthalten (Raspberry Pi bzw. arm64). Bitte SMB/Samba nutzen.";

/// The dated file name for a backup taken at `now_ms` (UTC), chronologically
/// sortable by plain string order.
pub fn backup_filename(now_ms: u64) -> String {
    let (y, mo, d, h, mi, s) = civil_from_ms(now_ms);
    format!("{BACKUP_PREFIX}{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}{BACKUP_SUFFIX}")
}

/// Given the backup files on the share and how many to keep, the names to delete
/// (oldest first). The dated names sort chronologically, so keeping the last
/// `keep` by name keeps the newest.
pub fn prune(entries: Vec<String>, keep: u32) -> Vec<String> {
    let mut entries: Vec<String> = entries
        .into_iter()
        .filter(|name| name.ends_with(BACKUP_SUFFIX))
        .collect();
    entries.sort();
    let keep = keep.max(1) as usize;
    if entries.len() <= keep {
        return Vec::new();
    }
    let remove = entries.len() - keep;
    entries.into_iter().take(remove).collect()
}

/// Uploads left over from an interrupted run (`*.jdbak.part`), other than `current`.
fn stale_parts(entries: &[String], current: &str) -> Vec<String> {
    entries
        .iter()
        .filter(|name| name.ends_with(PART_SUFFIX) && name.as_str() != current)
        .cloned()
        .collect()
}

/// Delay before the next scheduled try after `failures` consecutive failures:
/// [`RETRY_BASE_MS`], doubling, capped at the regular interval.
fn retry_delay_ms(failures: u32, interval_ms: u64) -> u64 {
    let shift = failures.saturating_sub(1).min(8);
    (RETRY_BASE_MS << shift).min(interval_ms)
}

/// Split a Unix-millisecond instant into UTC `(year, month, day, hour, min, sec)`.
/// Uses Howard Hinnant's `civil_from_days`, so it needs no date-library dependency
/// and is deterministic for the file-name stamp.
fn civil_from_ms(ms: u64) -> (i64, u32, u32, u32, u32, u32) {
    let secs = (ms / 1000) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = (rem / 3600) as u32;
    let minute = ((rem % 3600) / 60) as u32;
    let second = (rem % 60) as u32;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day, hour, minute, second)
}

/// Build, seal and upload one backup, then prune the share to the newest `keep`.
/// Returns an error string on any step so the caller can surface and record it.
pub fn run_once(state: &AppState) -> Result<(), String> {
    let cfg = state.config.get().backup_sync;
    if cfg.backup_password.is_empty() {
        return Err("Kein Backup-Passwort gesetzt".to_owned());
    }
    if cfg.host.trim().is_empty() || cfg.share.trim().is_empty() {
        return Err("Host und Share m\u{fc}ssen gesetzt sein".to_owned());
    }
    let transport = transport_for(&cfg)?;

    // Build and seal in a tight scope so the plaintext config (which can be large
    // on a node with many list entries) is freed as soon as it is sealed, and never
    // held alongside the sealed copy longer than needed. Keeping several full copies
    // of the config in memory at once is what can push a tight node into OOM.
    let json = {
        let mut backup = crate::build_backup(state)?;
        // Strip the write-only secrets even though the file is sealed, exactly as
        // the manual download does; the backup password alone must never reveal them.
        crate::redact_settings_secrets(&mut backup.settings);
        serde_json::to_vec(&backup).map_err(|error| error.to_string())?
    };
    let sealed = justdns_secret::seal_backup(&cfg.backup_password, &json);
    drop(json);

    // Stage the sealed bytes to a local temp file and upload from there, so the
    // transport streams from disk instead of holding yet another in-memory copy
    // during the (slow) upload.
    let name = backup_filename(crate::now_ms());
    let tmp = unique_temp_path(&name);
    {
        let mut file = std::fs::File::create(&tmp)
            .map_err(|error| format!("Temp-Datei lie\u{df} sich nicht anlegen: {error}"))?;
        file.write_all(&sealed)
            .map_err(|error| format!("Temp-Datei lie\u{df} sich nicht schreiben: {error}"))?;
    }
    let expected = sealed.len() as u64;
    drop(sealed);
    // Upload under a `.part` name and rename once complete, so an interrupted
    // upload never looks like a finished backup (and is never pruned as one).
    let part = format!("{name}{PART_SUFFIX}");
    let put = transport.put(&part, &tmp);
    let _ = std::fs::remove_file(&tmp);
    if let Err(error) = put {
        let _ = transport.delete(&part);
        return Err(error);
    }
    transport.rename(&part, &name)?;
    // Old copies are pruned only after the new one is verified on the share.
    match transport.size(&name)? {
        Some(size) if size == expected => {}
        Some(size) => {
            return Err(format!(
                "Upload unvollst\u{e4}ndig: {size} von {expected} Bytes auf dem Share"
            ));
        }
        None => return Err("Upload nach dem Umbenennen nicht auf dem Share".to_owned()),
    }

    // Pruning is best-effort: a failed list or delete must not fail an otherwise
    // successful upload, so a transient share error just leaves the extra copies.
    match transport.list() {
        Ok(entries) => {
            for stale in stale_parts(&entries, &part)
                .into_iter()
                .chain(prune(entries, cfg.keep))
            {
                if let Err(error) = transport.delete(&stale) {
                    warn!(%error, file = %stale, "config backup: could not prune old file");
                    justdns_journal::warn(justdns_journal::Area::Backup, "prune")
                        .detail(format!("{stale}: {error}"))
                        .record();
                }
            }
        }
        Err(error) => {
            warn!(%error, "config backup: could not list share for pruning");
            justdns_journal::warn(justdns_journal::Area::Backup, "prune")
                .detail(format!("share not listable: {error}"))
                .record();
        }
    }
    Ok(())
}

/// Verify the configuration by writing a tiny probe file to the share and removing
/// it again (the "test connection" action). The probe name is not a backup name,
/// so it is never listed or pruned as one.
pub fn test_connection(cfg: &BackupSync) -> Result<(), String> {
    let transport = transport_for(cfg)?;
    let probe = format!("justdns-writetest-{}.tmp", crate::now_ms());
    let tmp = unique_temp_path(&probe);
    std::fs::write(&tmp, b"justdns connectivity probe")
        .map_err(|error| format!("Probe-Datei lie\u{df} sich nicht anlegen: {error}"))?;
    let put = transport.put(&probe, &tmp);
    let _ = std::fs::remove_file(&tmp);
    put?;
    transport.delete(&probe)
}

/// Write the outcome of a run back into the config as status (never a secret), so
/// the UI can show when the last backup ran and whether it worked.
pub fn record_result(state: &AppState, ok: bool, error: String) {
    let result = state.config.update(|settings| {
        settings.backup_sync.last_run_ms = crate::now_ms();
        settings.backup_sync.last_ok = ok;
        settings.backup_sync.last_error = error;
    });
    if let Err(error) = result {
        warn!(%error, "config backup: could not persist run status");
    }
}

/// Persist only the attempt time, before a run starts its heavy build and upload.
/// If the process is killed mid-backup (for example an OOM kill on a tight node),
/// `last_run_ms` is already advanced, so the scheduler does not treat the backup as
/// due again on the next start and loop. The outcome fields stay as they were and
/// are set correctly by [`record_result`] once a run actually finishes.
fn mark_attempt(state: &AppState) {
    let result = state
        .config
        .update(|settings| settings.backup_sync.last_run_ms = crate::now_ms());
    if let Err(error) = result {
        warn!(%error, "config backup: could not persist attempt time");
    }
}

/// Start the scheduler thread: it wakes periodically and, when auto-backup is on
/// and this node is the primary (or standalone), runs a backup once the configured
/// interval has elapsed since the last one. Mirrors the other `serve()` background
/// loops. Only one node per cluster backs up (see `runs_cluster_backup`) so a
/// cluster does not write N copies at once; a manual "back up now" is allowed on
/// any node.
pub fn spawn_scheduler(state: AppState) {
    crate::liveness::spawn_supervised("backup-scheduler", None, move || {
        // A short warm-up so the stores and config are up before the first check.
        std::thread::sleep(Duration::from_secs(90));
        // Consecutive failed runs since start (in memory only).
        let mut failures: u32 = 0;
        move || {
            let cfg = state.config.get().backup_sync;
            if cfg.enabled && crate::runs_cluster_backup(&state) {
                let interval_ms = u64::from(cfg.interval_hours.max(1)) * 3_600_000;
                // After a failure retry sooner, with backoff, instead of a full interval.
                let wait_ms = if failures > 0 || (cfg.last_run_ms != 0 && !cfg.last_ok) {
                    retry_delay_ms(failures.max(1), interval_ms)
                } else {
                    interval_ms
                };
                let due = cfg.last_run_ms == 0
                    || crate::now_ms().saturating_sub(cfg.last_run_ms) >= wait_ms;
                if due {
                    // Record the attempt before the heavy run, so a crash mid-backup
                    // cannot leave the backup "due" and make the next start loop.
                    mark_attempt(&state);
                    let started = std::time::Instant::now();
                    match run_once(&state) {
                        Ok(()) => {
                            failures = 0;
                            record_result(&state, true, String::new());
                            info!("config backup uploaded to share");
                            justdns_journal::ok(justdns_journal::Area::Backup, "run")
                                .detail(format!(
                                    "scheduled backup uploaded ({:?} {}/{})",
                                    cfg.protocol, cfg.host, cfg.share
                                ))
                                .took(started)
                                .record();
                        }
                        Err(error) => {
                            failures = failures.saturating_add(1);
                            record_result(&state, false, error.clone());
                            warn!(%error, failures, "config backup failed; retrying sooner");
                            justdns_journal::fail(justdns_journal::Area::Backup, "run")
                                .detail(format!(
                                    "scheduled backup failed ({failures} in a row): {error}"
                                ))
                                .took(started)
                                .record();
                        }
                    }
                }
            }
            std::thread::sleep(SCHEDULER_TICK);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_is_dated_and_sorts_chronologically() {
        // 2026-11-19 03:00:00 UTC = 1_795_057_200_000 ms.
        let name = backup_filename(1_795_057_200_000);
        assert_eq!(name, "justdns-backup-20261119-030000.jdbak");
        // A later instant sorts after an earlier one by plain string order.
        let later = backup_filename(1_795_057_200_000 + 3_600_000);
        assert!(later > name);
    }

    #[test]
    fn prune_keeps_the_newest() {
        let entries = vec![
            "justdns-backup-20261101-030000.jdbak".to_owned(),
            "justdns-backup-20261103-030000.jdbak".to_owned(),
            "justdns-backup-20261102-030000.jdbak".to_owned(),
        ];
        let remove = prune(entries, 2);
        assert_eq!(
            remove,
            vec!["justdns-backup-20261101-030000.jdbak".to_owned()]
        );
    }

    #[test]
    fn prune_ignores_part_files_and_stale_parts_are_found() {
        let entries = vec![
            "justdns-backup-20261101-030000.jdbak".to_owned(),
            "justdns-backup-20261102-030000.jdbak.part".to_owned(),
            "justdns-backup-20261103-030000.jdbak".to_owned(),
        ];
        assert_eq!(
            prune(entries.clone(), 1),
            vec!["justdns-backup-20261101-030000.jdbak".to_owned()]
        );
        assert_eq!(
            stale_parts(&entries, "justdns-backup-20261104-030000.jdbak.part"),
            vec!["justdns-backup-20261102-030000.jdbak.part".to_owned()]
        );
        assert!(is_backup_entry("justdns-backup-20261102-030000.jdbak.part"));
        assert!(!is_backup_entry("justdns-writetest-1.tmp"));
    }

    #[test]
    fn nt_status_lines_count_as_failure_unless_tolerated() {
        let out = "NT_STATUS_ACCESS_DENIED opening remote file \\x.part";
        assert!(nt_status_failure(out, "", &[]).is_some());
        assert!(
            nt_status_failure(
                "",
                "NT_STATUS_NO_SUCH_FILE listing \\*",
                &["NT_STATUS_NO_SUCH_FILE"]
            )
            .is_none()
        );
        assert!(nt_status_failure("putting file x as y", "", &[]).is_none());
    }

    #[test]
    fn smb_ls_size_reads_the_size_column() {
        let out = "  justdns-backup-20261101-030000.jdbak      A     4711  Sat Nov  1 03:00:00 2026\n\n\t\t1234 blocks of size 4096. 99 blocks available\n";
        assert_eq!(
            smb_ls_size(out, "justdns-backup-20261101-030000.jdbak"),
            Some(4711)
        );
        assert_eq!(smb_ls_size(out, "other.jdbak"), None);
    }

    #[test]
    fn retry_delay_backs_off_but_never_past_the_interval() {
        let day = 24 * 3_600_000;
        assert_eq!(retry_delay_ms(1, day), RETRY_BASE_MS);
        assert_eq!(retry_delay_ms(2, day), 2 * RETRY_BASE_MS);
        assert_eq!(retry_delay_ms(30, day), day);
        assert_eq!(retry_delay_ms(1, 3_600_000), RETRY_BASE_MS);
    }

    #[cfg(unix)]
    #[test]
    fn a_hung_child_is_killed_after_the_timeout() {
        let mut cmd = Command::new("sleep");
        cmd.arg("5");
        let started = Instant::now();
        assert!(run_with_timeout(&mut cmd, Duration::from_millis(300)).is_err());
        assert!(started.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn prune_keeps_everything_when_under_the_limit() {
        let entries = vec!["justdns-backup-20261101-030000.jdbak".to_owned()];
        assert!(prune(entries, 14).is_empty());
    }

    #[test]
    fn prune_never_keeps_zero() {
        let entries = vec![
            "justdns-backup-20261101-030000.jdbak".to_owned(),
            "justdns-backup-20261102-030000.jdbak".to_owned(),
        ];
        // keep = 0 is clamped to 1, so exactly one survives.
        assert_eq!(prune(entries, 0).len(), 1);
    }

    #[test]
    fn scrub_hides_the_password() {
        assert_eq!(
            scrub("login as hunter2 failed", "hunter2"),
            "login as *** failed"
        );
        assert_eq!(scrub("no secret here", ""), "no secret here");
    }

    #[test]
    fn smb_args_carry_credentials_via_file_not_the_command_line() {
        let smb = SmbTransport {
            host: "nas".to_owned(),
            share: "backups".to_owned(),
            path: "justdns".to_owned(),
            username: "user".to_owned(),
            password: "hunter2".to_owned(),
            domain: "WORKGROUP".to_owned(),
        };
        let args = smb.base_args(Some(Path::new("/tmp/creds")));
        let joined = args.join(" ");
        assert!(
            joined.contains("-A /tmp/creds"),
            "authentication rides in the file"
        );
        assert!(
            !joined.contains("user%hunter2"),
            "the password never appears as a process argument"
        );

        // A guest share signs in anonymously; no credentials file involved.
        let guest = SmbTransport {
            username: String::new(),
            ..smb
        };
        assert!(guest.base_args(None).contains(&"-N".to_owned()));
    }
}
