// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The JustDNS binary: read the environment, build the resolver and serve.

mod config;
mod endpoints;
mod observer;
mod policy;
mod upgrade;

use std::collections::HashMap;
use std::env;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, RwLock};
use std::time::Duration;

use clap::{Parser, Subcommand};

use justdns_audit::AuditStore;
use justdns_auth::{DEFAULT_SESSION_TTL, SessionStore, UserStore};
use justdns_clients::ClientStore;
use justdns_config::{ConfigStore, CustomTransport, CustomUpstream, Settings, SpeedProfile};
use justdns_dns::cache::{CacheTuning, DnsCache};
use justdns_dns::cert_store::CertStore;
use justdns_dns::forward::Forwarder;
use justdns_dns::observer::QueryObserver;
use justdns_dns::pipeline::{Pipeline, PipelineOptions};
use justdns_dns::router::{Router, SharedRouter, lookup_ips};
use justdns_dns::server::Server;
use justdns_dns::tls::TlsManager;
use justdns_dns::upstream::{Upstream, UpstreamConfig, UpstreamMode as DnsUpstreamMode};
use justdns_filter::{
    Blocker, DomainSet, GeoBlockConfig, GeoBlocker, IpBlocker, PhishingConfig, PhishingDetector,
    PhishingMode, PolicyEngine,
};
use justdns_lists::ListStore;
use justdns_rewrite::{RewriteStore, Rewriter};
use justdns_schedule::ScheduleStore;
use justdns_secret::Sealer;
use justdns_store::Store;
use justdns_web::{LogBuffer, LogLevelControl, RingLayer, RuntimeStatus, liveness};
use tracing::{error, info, warn};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::prelude::*;
use tracing_subscriber::{EnvFilter, Layer, Registry};

use crate::config::{Config, DEFAULT_CACHE_CAPACITY};
use crate::endpoints::{EndpointSupervisor, PortalSupervisor};
use crate::observer::StoreObserver;

/// How many recent queries the dashboard's hot view keeps in memory.
const RECENT_CAPACITY: usize = 1000;

/// Capacity of the in-memory diagnostic-log ring shown on the System page.
const LOG_RING_CAPACITY: usize = 5000;
/// Default directory for the rotating diagnostic log — relative like the other
/// data paths, set to `/data/logs` in the container.
const DEFAULT_SYSLOG_DIR: &str = "logs";
/// Default hours of diagnostic log kept (one file per hour).
const DEFAULT_SYSLOG_RETENTION: usize = 24;
/// File log level: debug for JustDNS, per-connection paths stay at info.
const FILE_LOG_SPEC: &str = "info,justdns=debug,justdns_web=debug,justdns_lists=debug,justdns_store=debug,justdns_journal=debug,justdns_dns=debug,justdns_dns::server=info,justdns_dns::doh=info,justdns_dns::portal=info";

/// How often the subscribed external feeds are re-downloaded in the background.
const FEED_REFRESH_INTERVAL: Duration = Duration::from_secs(12 * 60 * 60);
/// How long after startup the first background refresh runs, so boot is not held
/// up by the network and the cached feeds serve in the meantime.
const FEED_REFRESH_DELAY: Duration = Duration::from_secs(30);
/// Feeds smaller than this are too small for a "shrank sharply" warning to mean
/// much, so the check only fires once a feed had at least this many entries.
const FEED_SHRINK_FLOOR: usize = 100;

/// Whether a feed shrank sharply enough to warn about: it previously held a
/// meaningful number of entries and has now lost more than half of them. A big,
/// sudden drop usually means a broken or truncated source rather than a genuine
/// edit, and silently losing block rules quietly weakens protection.
fn feed_shrank(previous: usize, entries: usize) -> bool {
    previous >= FEED_SHRINK_FLOOR && entries * 2 < previous
}

/// How often to ping each upstream to keep its connection warm between queries,
/// short enough to stay under typical DoT/DoH idle timeouts.
const UPSTREAM_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);

/// Upper bound for one keepalive round over all upstreams.
const KEEPALIVE_ROUND_TIMEOUT: Duration = Duration::from_secs(60);

/// Retry delays for feeds whose last fetch failed (the last one repeats).
const FEED_RETRY_BACKOFF: [Duration; 3] = [
    Duration::from_secs(5 * 60),
    Duration::from_secs(15 * 60),
    Duration::from_secs(60 * 60),
];
/// A critical minute-scale loop without a tick for this long fails `/api/health`.
const LOOP_STALE_AFTER: Duration = Duration::from_secs(5 * 60);
/// Name of the rebuild thread (liveness + status error).
const REBUILD_TASK: &str = "policy-rebuild";
/// A single rebuild running longer than this fails `/api/health`.
const REBUILD_STALE_AFTER: Duration = Duration::from_secs(15 * 60);
/// Delay before the startup report, so listener binds are settled.
const STARTUP_REPORT_DELAY: Duration = Duration::from_secs(15);
/// The idle rebuild thread wakes this often to tick its liveness.
const REBUILD_IDLE_TICK: Duration = Duration::from_secs(60);

#[derive(Parser)]
#[command(name = "justdns", version, about = "JustDNS — self-hosted DNS server")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// List all accounts (username + role)
    ListUsers,
    /// Reset a user's password
    ResetPassword {
        /// The username whose password to reset
        username: String,
        /// New password (omit for interactive prompt)
        #[arg(long)]
        password: Option<String>,
        /// Also remove MFA (TOTP + recovery codes)
        #[arg(long)]
        clear_mfa: bool,
    },
    /// Remove MFA (TOTP + recovery codes) without changing the password
    ClearMfa {
        /// The username whose MFA to remove
        username: String,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    if let Some(command) = cli.command {
        return match command {
            Commands::ListUsers => cmd_list_users(),
            Commands::ResetPassword { username, password, clear_mfa } => {
                cmd_reset_password(&username, password.as_deref(), clear_mfa)
            }
            Commands::ClearMfa { username } => cmd_clear_mfa(&username)
        };
    }

    // Vor allen Threads: glibc-Arenen begrenzen.
    tune_allocator();
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(run()),
        Err(error) => {
            eprintln!("cannot start the async runtime: {error}");
            ExitCode::FAILURE
        }
    }
}

fn resolve_paths() -> (PathBuf, PathBuf) {
    let data_dir = env::var("JUSTDNS_DATA_DIR")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let auth_path = env::var("JUSTDNS_AUTH_PATH")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| match &data_dir {
            Some(dir) => dir.join("auth.json"),
            None => PathBuf::from("auth.json"),
        });
    let key_path = env::var("JUSTDNS_SECRET_KEY_PATH")
        .ok()
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("master.key"));
    (auth_path, key_path)
}

fn cmd_list_users() -> ExitCode {
    let (auth_path, key_path) = resolve_paths();
    let sealer = match Sealer::load_or_create(&key_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot load secret key: {e}");
            return ExitCode::FAILURE;
        }
    };
    let store = match UserStore::load(&auth_path, &sealer) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot load accounts: {e}");
            return ExitCode::FAILURE;
        }
    };
    let users = store.list();
    if users.is_empty() {
        println!("no accounts configured");
        return ExitCode::SUCCESS;
    }
    println!("{:<20} {:<10}", "USERNAME", "ROLE");
    println!("{}", "-".repeat(32));
    for u in &users {
        println!("{:<20} {:<10}", u.username, format!("{:?}", u.role));
    }
    ExitCode::SUCCESS
}

fn cmd_reset_password(username: &str, password: Option<&str>, clear_mfa: bool) -> ExitCode {
    let (auth_path, key_path) = resolve_paths();
    let sealer = match Sealer::load_or_create(&key_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot load secret key: {e}");
            return ExitCode::FAILURE;
        }
    };
    let store = match UserStore::load(&auth_path, &sealer) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot load accounts: {e}");
            return ExitCode::FAILURE;
        }
    };
    if !store.exists(username) {
        eprintln!("user '{username}' does not exist");
        return ExitCode::FAILURE;
    }
    let new_pw = match password {
        Some(pw) => pw.to_owned(),
        None => {
            let pw1 = match rpassword::prompt_password("New password: ") {
                Ok(pw) => pw,
                Err(e) => {
                    eprintln!("cannot read password: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let pw2 = match rpassword::prompt_password("Repeat password: ") {
                Ok(pw) => pw,
                Err(e) => {
                    eprintln!("cannot read password: {e}");
                    return ExitCode::FAILURE;
                }
            };
            if pw1 != pw2 {
                eprintln!("passwords do not match");
                return ExitCode::FAILURE;
            }
            pw1
        }
    };
    match store.set_password(username, &new_pw) {
        Ok(()) => {
            if clear_mfa {
                if store.mfa_enabled(username) {
                    if let Err(e) = store.clear_mfa(username) {
                        eprintln!("password reset, but cannot clear MFA: {e}");
                        return ExitCode::FAILURE;
                    }
                    println!("password and MFA for '{username}' have been reset");
                } else {
                    println!("password for '{username}' has been reset (MFA was not active)");
                }
            } else if store.mfa_enabled(username) {
                println!("password for '{username}' has been reset (MFA is still active)");
            } else {
                println!("password for '{username}' has been reset");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cannot set password: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_clear_mfa(username: &str) -> ExitCode {
    let (auth_path, key_path) = resolve_paths();
    let sealer = match Sealer::load_or_create(&key_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot load secret key: {e}");
            return ExitCode::FAILURE;
        }
    };
    let store = match UserStore::load(&auth_path, &sealer) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("cannot load accounts: {e}");
            return ExitCode::FAILURE;
        }
    };
    if !store.exists(username) {
        eprintln!("user '{username}' does not exist");
        return ExitCode::FAILURE;
    }
    if !store.mfa_enabled(username) {
        println!("user '{username}' has no active MFA");
        return ExitCode::SUCCESS;
    }
    match store.clear_mfa(username) {
        Ok(()) => {
            println!("MFA for '{username}' has been removed");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cannot clear MFA: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> ExitCode {
    // Diagnostic logging comes up before anything else — before the main
    // configuration is even parsed — so a configuration error is itself captured
    // in the log ring and the rotating file. Its few settings are read straight
    // from the environment here (default on, to ./logs, 24 hourly files).
    let log_dir = env::var("JUSTDNS_SYSLOG_DIR").unwrap_or_else(|_| DEFAULT_SYSLOG_DIR.to_owned());
    let log_retention = env::var("JUSTDNS_SYSLOG_RETENTION")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(DEFAULT_SYSLOG_RETENTION);
    let log_to_file = env::var("JUSTDNS_SYSLOG")
        .map(|value| !syslog_disabled(&value))
        .unwrap_or(true);
    let (log_buffer, _log_guard, log_level) = init_tracing(log_to_file, &log_dir, log_retention);
    let retention = Duration::from_secs(log_retention.max(1) as u64 * 3600);
    let file_dir = log_to_file.then(|| PathBuf::from(&log_dir));
    if let Some(dir) = &file_dir {
        justdns_journal::init(dir, retention);
    }
    justdns_web::support::configure(file_dir, early_data_dir(), log_buffer.clone(), retention);
    liveness::install_panic_hook();
    // Version + run marker before the config: an unclean previous run is
    // reported even when this start fails on the configuration.
    let version = justdns_web::support::app_version().to_owned();
    justdns_web::support::mark_running(&version);
    let mut run_guard = RunGuard { clean: false };

    let mut config = match Config::from_env() {
        Ok(config) => config,
        Err(error) => {
            error!(%error, "invalid configuration");
            return ExitCode::FAILURE;
        }
    };

    // Live runtime status for the health and diagnostics endpoints. The version
    // is the release tag the image was built with (version file, then APP_VERSION), falling back to
    // the crate version for local builds.
    let status = RuntimeStatus::new(version.clone());
    justdns_journal::info(justdns_journal::Area::System, "start")
        .detail(format!("version {version}"))
        .record();
    justdns_web::support::spawn_pruner();
    spawn_heap_trim();

    // Before any store opens: refuse data from a newer release, then stamp ours.
    let data_dir = config.data_dir.clone().unwrap_or_else(|| {
        config
            .config_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    });
    if let Err(error) = upgrade::check_data_format(&data_dir, &version) {
        error!(%error, "refusing to start on this data directory");
        return ExitCode::FAILURE;
    }

    // The environment seeds the editable settings on first run; afterwards the
    // config file is the source of truth. IPv6 is published as a live flag the
    // pipeline reads per query.
    let seed = Settings {
        ipv6: config.ipv6_enabled,
        listen_ipv6: config.ipv6_enabled,
        web_https: justdns_config::WebHttps {
            enabled: true,
            redirect_http: true,
            ..Default::default()
        },
        // Neuinstallationen antworten nur im eigenen Netz. Ein bestehendes
        // config.json wird nie vom Seed angefasst, dort bleibt der Schalter, wie
        // er ist: ein absichtlich oeffentlicher Resolver bleibt erreichbar.
        private_clients_only: true,
        ..Settings::default()
    };
    // The at-rest key seals the secret files (accounts, config) on disk. It lives
    // in its own volume, generated on first boot; load_or_create mints it once and
    // reads it thereafter. A missing key against already-sealed files fails those
    // loads closed below, rather than silently starting empty.
    if let Err(error) = upgrade::check_key_present(
        &config.secret_key_path,
        &[config.config_path.as_path(), config.auth_path.as_path()],
    ) {
        error!(%error, "refusing to create a new at-rest secret key");
        return ExitCode::FAILURE;
    }
    let sealer = match Sealer::load_or_create(&config.secret_key_path) {
        Ok(sealer) => sealer,
        Err(error) => {
            error!(%error, "cannot load or create the at-rest secret key");
            return ExitCode::FAILURE;
        }
    };

    let config_store = match ConfigStore::load(&config.config_path, seed, &sealer) {
        Ok(store) => store,
        Err(error) => {
            error!(%error, "cannot load the configuration");
            return ExitCode::FAILURE;
        }
    };

    // Dual-stack: when the user turned IPv6 listening on in the UI and no
    // explicit JUSTDNS_*_LISTEN env var overrides the defaults, rebind every
    // listener on [::] so IPv6-only clients can reach the node.
    let ipv6_listen = config_store.get().listen_ipv6;
    if ipv6_listen {
        config.apply_dual_stack();
    }
    status.set_listen_ipv6(ipv6_listen);

    info!(
        listen = %config.listen,
        web = %config.web_listen,
        ipv6 = ipv6_listen,
        db = %config.db_path.display(),
        config = %config.config_path.display(),
        upstreams = config.upstreams.upstreams.len(),
        "starting JustDNS"
    );

    // The account list lives next to the config. On first run it is empty, and
    // the web UI's setup screen creates the single administrator; logins are
    // tracked in memory, so a restart simply asks for the password again.
    let users = match UserStore::load(&config.auth_path, &sealer) {
        Ok(users) => users,
        Err(error) => {
            error!(%error, "cannot load the account store");
            return ExitCode::FAILURE;
        }
    };
    info!(configured = users.is_configured(), "loaded account store");

    // Env-based password reset: JUSTDNS_RESET_PASSWORD=username:password
    if let Ok(value) = env::var("JUSTDNS_RESET_PASSWORD") {
        // SAFETY: remove_var is safe here, single-threaded init before tokio workers.
        #[allow(deprecated)]
        unsafe {
            env::remove_var("JUSTDNS_RESET_PASSWORD");
        }
        let (name, pw) = match value.split_once(':') {
            Some(pair) => pair,
            None => {
                error!("JUSTDNS_RESET_PASSWORD: expected format username:password");
                return ExitCode::FAILURE;
            }
        };
        if !users.exists(name) {
            error!(username = name, "JUSTDNS_RESET_PASSWORD: user does not exist");
            return ExitCode::FAILURE;
        }
        match users.set_password(name, pw) {
            Ok(()) => {
                warn!(username = name, "password reset via JUSTDNS_RESET_PASSWORD");
            }
            Err(e) => {
                error!(username = name, %e, "JUSTDNS_RESET_PASSWORD: cannot set password");
                return ExitCode::FAILURE;
            }
        }
    }

    // Env-based MFA reset: JUSTDNS_CLEAR_MFA=username
    if let Ok(name) = env::var("JUSTDNS_CLEAR_MFA") {
        #[allow(deprecated)]
        unsafe {
            env::remove_var("JUSTDNS_CLEAR_MFA");
        }
        let name = name.trim();
        if !users.exists(name) {
            error!(username = name, "JUSTDNS_CLEAR_MFA: user does not exist");
            return ExitCode::FAILURE;
        }
        if users.mfa_enabled(name) {
            match users.clear_mfa(name) {
                Ok(()) => {
                    warn!(username = name, "MFA cleared via JUSTDNS_CLEAR_MFA");
                }
                Err(e) => {
                    error!(username = name, %e, "JUSTDNS_CLEAR_MFA: cannot clear MFA");
                    return ExitCode::FAILURE;
                }
            }
        } else {
            info!(username = name, "JUSTDNS_CLEAR_MFA: user has no active MFA");
        }
    }

    let sessions = SessionStore::new(DEFAULT_SESSION_TTL);

    let (store, writer) = match Store::open(&config.db_path, RECENT_CAPACITY) {
        Ok(pair) => pair,
        Err(error) => {
            error!(%error, "cannot open the query log");
            return ExitCode::FAILURE;
        }
    };
    let observer: Arc<dyn QueryObserver> = Arc::new(StoreObserver::new(
        store.clone(),
        config_store.query_log_flag(),
    ));

    // Nur hinterlegte Listen blocken, ohne Liste wird alles aufgelöst.
    let blocker = Arc::new(Blocker::new());

    // The user's own allow/block entries and feed subscriptions live on the data
    // volume. Loading them pushes the merged sets into the blocker at once, from
    // the on-disk feed caches, so no network is needed to start filtering.
    let lists = match ListStore::load(&config.lists_path, &config.lists_cache_dir, blocker.clone())
    {
        Ok(lists) => lists,
        Err(error) => {
            error!(%error, "cannot load the user lists");
            return ExitCode::FAILURE;
        }
    };
    info!(
        allow = blocker.allow_len(),
        custom = blocker.custom_len(),
        "loaded user lists"
    );

    // Refresh the subscribed feeds in the background: once shortly after boot,
    // then on a long interval. Each pass is blocking (it downloads), so it runs
    // on the blocking pool and never stalls the resolver or the web server.
    spawn_feed_refresh(lists.clone(), status.clone());
    spawn_custom_list_refresh(lists.clone());

    // Local DNS rewrites (name → IP) live on the data volume too. Loading them
    // fills the shared rewriter the pipeline reads per query, so a mapping takes
    // effect at once and survives a restart.
    let rewriter = Arc::new(Rewriter::new());
    // JustZone live table, filled by the zone service once the module is on.
    let zone_table = Arc::new(justdns_zone::Zones::new());
    let rewrites = match RewriteStore::load(&config.rewrites_path, rewriter.clone()) {
        Ok(rewrites) => rewrites,
        Err(error) => {
            error!(%error, "cannot load the DNS rewrites");
            return ExitCode::FAILURE;
        }
    };
    info!(rewrites = rewriter.len(), "loaded DNS rewrites");

    // Named clients (devices) live on the data volume too. They are a read-time
    // label for the log and statistics, so loading them just makes the store
    // available to the web layer — nothing is pushed into the DNS path.
    let clients = match ClientStore::load(&config.clients_path) {
        Ok(clients) => clients,
        Err(error) => {
            error!(%error, "cannot load the named clients");
            return ExitCode::FAILURE;
        }
    };
    info!(clients = clients.view().len(), "loaded named clients");

    // Schedules (recurring time windows) live on the data volume too. The store
    // feeds the policy rebuild, the minute ticker and the web layer.
    let schedules = match ScheduleStore::load(&config.schedules_path) {
        Ok(schedules) => schedules,
        Err(error) => {
            error!(%error, "cannot load the schedules");
            return ExitCode::FAILURE;
        }
    };
    info!(schedules = schedules.view().len(), "loaded schedules");

    // The security audit log (logins, account and settings changes) lives on the
    // data volume so it survives restarts, and is bounded to the most recent
    // entries so it cannot grow without limit.
    let audit = match AuditStore::load(&config.audit_path) {
        Ok(audit) => audit,
        Err(error) => {
            error!(%error, "cannot load the audit log");
            return ExitCode::FAILURE;
        }
    };
    info!(audit = audit.len(), "loaded audit log");

    // The client-scoped policy engine the DNS pipeline consults. The coordinator
    // folds the global lists, the groups, the devices and the schedules open right
    // now into one resolved policy per device plus a global default, and
    // republishes whenever any of them change (each store runs the rebuild through
    // its on-change hook; the ticker reruns it when a window opens or closes).
    let policy_engine = Arc::new(PolicyEngine::new());
    rebuild_policies(
        &policy_engine,
        &lists,
        &clients,
        &schedules,
        &config_store.get(),
    );
    // The phishing detector the pipeline consults: brand lookalike/Punycode
    // imitations plus the newly-registered-domain warn set from the warn feeds.
    // Rebuilt live when the phishing settings or the warn feeds change, like the
    // policy engine, so a dashboard edit takes effect on the next query.
    let phishing_detector = Arc::new(PhishingDetector::new());
    configure_phishing(&phishing_detector, &config_store.get(), &lists);
    // The response-IP block set the pipeline checks each answer against: the union
    // of the enabled IP feeds. A list-derived global object like the phishing
    // detector, republished live when the IP feeds change.
    let ip_blocker = Arc::new(IpBlocker::new());
    publish_ip_block(&ip_blocker, &lists);
    // The answer-IP allow set that overrides the block: the built-in CDN allowlist,
    // always active and not user-editable. Republished alongside the block set.
    let ip_allower = Arc::new(IpBlocker::new());
    publish_ip_allow(&ip_allower, &lists);
    // Every heavy rebuild runs on one dedicated thread fed by a coalescing queue:
    // the store hooks only flag what to redo (cheap, any thread), so at most one
    // rebuild runs at a time, a burst collapses into one pass, and no tokio worker
    // or web handler ever blocks on re-materializing the feeds.
    let rebuilds = RebuildQueue::spawn(RebuildTargets {
        engine: policy_engine.clone(),
        lists: lists.clone(),
        clients: clients.clone(),
        schedules: schedules.clone(),
        config: config_store.clone(),
        detector: phishing_detector.clone(),
        ip_blocker: ip_blocker.clone(),
        ip_allower: ip_allower.clone(),
    });
    {
        let rebuilds = rebuilds.clone();
        // The warn feeds and the IP feeds live in the lists store, so a list change
        // redoes the policies, the phishing NRD set and both IP sets.
        lists.on_change(move || rebuilds.request(Rebuild::ALL));
    }
    // Conditional Forwarding: compiled once here, then republished on every
    // settings or device change (cheap, skipped when nothing relevant changed).
    let forwarder = Arc::new(Forwarder::new());
    publish_forwarding(&forwarder, &config_store.get(), &clients);
    {
        let rebuilds = rebuilds.clone();
        let forwarder = forwarder.clone();
        let config = config_store.clone();
        let store = clients.clone();
        clients.on_change(move || {
            publish_forwarding(&forwarder, &config.get(), &store);
            rebuilds.request(Rebuild::POLICIES);
        });
    }
    {
        let rebuilds = rebuilds.clone();
        schedules.on_change(move || rebuilds.request(Rebuild::POLICIES));
    }

    // The upstream pool and the cache tuning both follow the live settings: the
    // speed profile chooses which resolvers run and how eagerly answers are
    // cached, the encryption toggle picks DoT vs plaintext, and the mode decides
    // how the resolvers are combined. The router sits behind a swappable handle
    // so a dashboard change takes effect without a restart; the keepalive task
    // warms whichever router is current.
    let settings = config_store.get();
    let overridden = config.upstreams_overridden;
    let pinned = config.upstreams.upstreams.clone();
    // DNSSEC validation switch, shared by every upstream client in the router.
    // Seeded from JUSTDNS_DNSSEC (off by default) and handed to each router the
    // config store rebuilds, so the setting survives an upstream change. Held as
    // one shared flag so a future dashboard toggle can flip validation live.
    let dnssec_validate = Arc::new(AtomicBool::new(config.dnssec_enabled));
    if config.dnssec_enabled {
        info!("DNSSEC validation enabled — signed answers are verified, Bogus is refused");
    }
    // Recursor lebt ueber Router-Umbauten hinweg (Caches bleiben warm).
    let recursive = Arc::new(justdns_dns::recursive::RecursiveClient::new(
        dnssec_validate.clone(),
    ));
    let bootstrap: Bootstrap = Arc::default();
    let bootstrap_wake = Arc::new(tokio::sync::Notify::new());
    // Ein Schreiber zur Zeit fuer den Upstream-Pool (on_change + Bootstrap).
    let pool_lock = Arc::new(Mutex::new(()));
    let initial_upstreams = upstreams_for(&settings, overridden, &pinned, &bootstrap);
    lists.set_upstream_hosts(upstream_host_names(&initial_upstreams));
    let shared_router = SharedRouter::new(Router::from_config_shared(
        &initial_upstreams,
        dnssec_validate.clone(),
        &recursive,
    ));
    spawn_upstream_keepalive(shared_router.clone());
    spawn_upstream_bootstrap(UpstreamBootstrap {
        config_store: config_store.clone(),
        router: shared_router.clone(),
        bootstrap: bootstrap.clone(),
        wake: bootstrap_wake.clone(),
        pool_lock: pool_lock.clone(),
        dnssec_validate: dnssec_validate.clone(),
        recursive: recursive.clone(),
        overridden,
        pinned: pinned.clone(),
    });
    // The cache's tuning is published behind a shared handle so the same profile
    // change retunes it live. One cache, shared by the resolver pipeline and the
    // web layer's "clear cache" action (the handle is cheap to clone).
    let cache_tuning = justdns_dns::cache::shared_tuning(cache_tuning_for(settings.speed_profile));
    let cache_capacity = if config.cache_capacity != DEFAULT_CACHE_CAPACITY {
        config.cache_capacity
    } else {
        let mb = settings.cache_size_mb.clamp(8, 1024) as u64;
        mb * 1024 * 1024
    };
    let cache = DnsCache::with_tuning(cache_capacity, cache_tuning.clone());

    // JustGeo: Antwort-IPs gegen Laender blocken. Die GeoDb wird ueber den
    // GeoDbHolder geladen, der Live-Reload nach DB-Updates ermoeglicht.
    let geo_country_path = env::var("JUSTDNS_GEOIP_COUNTRY_DB")
        .unwrap_or_else(|_| "/usr/share/justdns/geoip/dbip-country-lite.mmdb".to_owned());
    let geo_asn_path = env::var("JUSTDNS_GEOIP_ASN_DB")
        .unwrap_or_else(|_| "/usr/share/justdns/geoip/dbip-asn-lite.mmdb".to_owned());
    let geo_holder: Option<Arc<justdns_geoip::GeoDbHolder>> = {
        let country = std::path::PathBuf::from(&geo_country_path);
        let asn = std::path::PathBuf::from(&geo_asn_path);
        let holder = justdns_geoip::GeoDbHolder::new(country, asn);
        if holder.get().is_some() {
            Some(Arc::new(holder))
        } else {
            None
        }
    };
    let geo_blocker: Option<Arc<GeoBlocker>> = geo_holder.as_ref().map(|_| {
        let m = &settings.modules.just_geo;
        let blocker = GeoBlocker::new();
        blocker.publish(&GeoBlockConfig {
            enabled: m.enabled,
            countries: m.blocked_countries.clone(),
            asns: Vec::new(),
            allow_countries: m.allow_countries.clone(),
            allow_asns: if m.allow_asns.is_empty() {
                vec![13335, 15169, 20940, 16509, 8075]
            } else {
                m.allow_asns.clone()
            },
        });
        Arc::new(blocker)
    });

    let pipeline = Pipeline::new(
        cache.clone(),
        Arc::new(shared_router.clone()),
        PipelineOptions {
            ipv6_enabled: config_store.ipv6_flag(),
            safe_search: config_store.safe_search_flag(),
            uncloak_cname: config_store.uncloak_cname_flag(),
            block_null_ip: config_store.block_null_ip_flag(),
            block_ttl: config_store.block_ttl_value(),
            dnssec_validate: dnssec_validate.clone(),
            pause_until: config_store.blocking_pause_flag(),
            drain_until: config_store.drain_flag(),
            ip_block: Some(ip_blocker.clone()),
            ip_allow: Some(ip_allower.clone()),
            private_clients_only: config_store.private_clients_only_flag(),
            system_bypass: {
                let cs = config_store.clone();
                Some(Arc::new(move |name: &str| {
                    let s = cs.get();
                    if s.modules.just_speed.enabled && s.modules.just_speed.consent_given {
                        justdns_web::justspeed::SPEED_BYPASS_DOMAINS
                            .iter()
                            .any(|d| name == *d || name.ends_with(&format!(".{d}")))
                    } else {
                        false
                    }
                }) as Arc<dyn Fn(&str) -> bool + Send + Sync>)
            },
            geo_block: geo_blocker.clone(),
            geo_db: geo_holder.clone(),
        },
    )
    .with_observer(observer)
    .with_policy_engine(policy_engine.clone())
    .with_phishing_detector(phishing_detector.clone())
    .with_rewriter(rewriter.clone())
    .with_zones(zone_table.clone())
    .with_forwarder(forwarder.clone());
    let server = Server::new(pipeline);

    // GeoIP-Datenbank Auto-Refresh (prueft taeglich, Dateialter > 45 Tage = stale).
    if let Some(holder) = geo_holder.clone() {
        spawn_geoip_refresh(holder);
    }

    // Encrypted client-DNS (DoT/DoH). The TLS material lives on the data volume
    // and is minted self-signed on first start; if it cannot be prepared we log
    // and carry on without the encrypted endpoints rather than failing to boot.
    // The supervisor brings the listeners up to match the settings and keeps
    // them in step on every later change (folded into the on_change below).
    // The shared certificate store backs DoT/DoH and the module web server. It seeds a
    // default self-signed certificate on first start, importing the single-cert
    // era's material from `tls_dir` when present.
    // Collect the local IPs so the default certificate covers IP-based access.
    let cert_ips: Vec<std::net::IpAddr> = {
        let listen_ip = config.web_listen.ip();
        if !listen_ip.is_unspecified() {
            vec![listen_ip]
        } else {
            justdns_web::support::system::local_ipv4()
                .into_iter()
                .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
                .collect()
        }
    };
    let certs = match CertStore::load_or_init(
        &config.certs_dir,
        Some(config.tls_dir.as_path()),
        &settings.encrypted_dns.hostname,
        &cert_ips,
    ) {
        Ok(store) => {
            justdns_journal::ok(justdns_journal::Area::Tls, "cert-store")
                .detail("certificate store ready")
                .record();
            Some(store)
        }
        Err(error) => {
            error!(%error, dir = %config.certs_dir.display(), "cannot prepare the certificate store; DoT/DoH and the module web server disabled");
            justdns_journal::fail(justdns_journal::Area::Tls, "cert-store")
                .detail(format!(
                    "{} at {}: DoT/DoH and the module web server are off",
                    error,
                    config.certs_dir.display()
                ))
                .record();
            None
        }
    };
    let tls = certs.as_ref().and_then(|store| {
        match TlsManager::new(
            store.clone(),
            settings.encrypted_dns.dot_cert_id.clone(),
            settings.encrypted_dns.doh_cert_id.clone(),
        ) {
            Ok(tls) => {
                justdns_journal::ok(justdns_journal::Area::Tls, "tls-init")
                    .detail("DoT/DoH TLS ready")
                    .record();
                Some(tls)
            }
            Err(error) => {
                error!(%error, "cannot build the DoT/DoH TLS configs; encrypted endpoints disabled");
                justdns_journal::fail(justdns_journal::Area::Tls, "tls-init")
                    .detail(format!("{error}: DoT/DoH off"))
                    .record();
                None
            }
        }
    });
    let supervisor = tls.clone().map(|tls| {
        EndpointSupervisor::new(
            server.pipeline(),
            tls,
            config.dot_listen,
            config.doh_listen,
            &settings.encrypted_dns,
            status.clone(),
        )
    });
    // JustHome portals: own hostnames, served by the module web server.
    let home = justdns_web::home::HomeService::new(
        config_store.clone(),
        users.clone(),
        audit.clone(),
        rewriter.clone(),
    );
    // JustPort short names: own file, redirect handler on the same listener.
    let port = justdns_web::justport::PortService::load(
        &config.justport_path,
        config_store.clone(),
        rewriter.clone(),
        home.clone(),
    );
    // JustZone: own file, live table read by the pipeline.
    let zones = justdns_web::justzone::ZoneService::load(
        &config.zones_path,
        config_store.clone(),
        rewriter.clone(),
        zone_table.clone(),
    );
    // JustConnect: SSH hosts and sealed credentials.
    let justconnect_runs_path = config.justconnect_path.with_file_name("justconnect-runs.json");
    let connect = justdns_web::connect::ConnectService::load(
        &config.justconnect_path,
        &config.justconnect_secrets_path,
        &justconnect_runs_path,
        sealer.clone(),
    );
    // JustACME: sealed providers, orders and account keys.
    let acme = justdns_web::justacme::AcmeService::load(
        &config.justacme_path,
        sealer.clone(),
        config_store.clone(),
    );
    // JustDHCP: load from data dir, server IP from web listen address.
    let dhcp = justdns_dhcp::DhcpService::load(
        &config.justdhcp_path,
        match config.web_listen.ip() {
            std::net::IpAddr::V4(ip) if !ip.is_unspecified() => ip,
            _ => std::net::Ipv4Addr::new(0, 0, 0, 0),
        },
    );

    let speed = justdns_web::justspeed::SpeedService::load(
        &config.justspeed_path,
    );

    // DHCP → DNS: bei Lease-Vergabe A-Record in JustZone eintragen/entfernen.
    {
        let zones_for_dhcp = zones.clone();
        dhcp.set_dns_callback(std::sync::Arc::new(move |hostname: &str, ip: std::net::Ipv4Addr, add: bool| {
            let zone_name = "dhcp".to_owned();
            let mut current = zones_for_dhcp.snapshot();
            let zone_idx = current.iter().position(|z| z.name == zone_name);
            if add {
                let record = justdns_zone::ZoneRecord {
                    label: hostname.to_owned(),
                    kind: justdns_zone::RecordKind::Address,
                    ips: vec![std::net::IpAddr::V4(ip)],
                    aliases: Vec::new(),
                    target: String::new(),
                    ttl: Some(60),
                    enabled: true,
                    note: String::new(),
                    cert: Default::default(),
                    last_seen: None,
                };
                match zone_idx {
                    Some(idx) => {
                        let zone = &mut current[idx];
                        zone.records.retain(|r| r.label != hostname);
                        zone.records.push(record);
                    }
                    None => {
                        current.push(justdns_zone::Zone {
                            name: zone_name,
                            enabled: true,
                            default_ttl: 60,
                            unknown: Default::default(),
                            note: "DHCP-Leases".to_owned(),
                            records: vec![record],
                        });
                    }
                }
            } else if let Some(idx) = zone_idx {
                current[idx].records.retain(|r| !(r.label == hostname && r.ips.contains(&std::net::IpAddr::V4(ip))));
                if current[idx].records.is_empty() {
                    current.remove(idx);
                }
            }
            let _ = zones_for_dhcp.replace(current);
        }));
    }

    // JustPort access lists: device groups.
    port.set_clients(clients.clone());
    // JustPort HTTPS: certificate per own domain, JustACME order to its certificate.
    if let Some(store) = &certs {
        let acme_port = acme.clone();
        let acme_home = acme.clone();
        port.set_tls_source(
            store.clone(),
            Box::new(move |link| justdns_web::justacme::cert_id_of(&acme_port, link)),
        );
        home.set_tls_source(
            store.clone(),
            Box::new(move |link| justdns_web::justacme::cert_id_of(&acme_home, link)),
        );
    }
    // JustDNS CA, one per cluster: JustPort .justdns names and minted certificates.
    match justdns_dns::local_ca::LocalCa::open(&config.local_ca_dir) {
        Ok(ca) => {
            if let Some(store) = &certs {
                store.set_local_ca(ca.clone());
            }
            home.set_local_ca(ca.clone());
            port.set_local_ca(ca)
        }
        Err(error) => warn!(%error, "local CA store unavailable"),
    }
    let portal: justdns_dns::portal::SharedPortal =
        Some(Arc::new(justdns_dns::portal::PortalChain::new(vec![
            home.clone(),
            port.clone(),
        ])));
    // The module web server JustHome and JustPort are reached at. Like DoT/DoH it
    // is optional and supervised.
    let portal_server = certs.clone().map(|store| {
        PortalSupervisor::new(
            store,
            portal.clone(),
            config.portal_http_listen,
            config.portal_https_listen,
            &settings.portal,
            home.active() || port.active(),
        )
    });
    // An entry change can start or stop the web listener.
    {
        let portal_server = portal_server.clone();
        let home = home.clone();
        let weak = Arc::downgrade(&port);
        let config_store = config_store.clone();
        port.set_on_change(Box::new(move || {
            let (Some(portal_server), Some(port)) = (&portal_server, weak.upgrade()) else {
                return;
            };
            portal_server.apply(
                &config_store.get().portal,
                home.active() || port.active(),
            );
        }));
    }

    // Reconfigure the live engine on every settings change: rebuild the router
    // from the new profile/mode/encryption, retune the cache, and rebuild the
    // per-client policies (the blocked services are part of the global default).
    // The config store runs this after each save, so the web layer needs no
    // extra wiring.
    {
        let router = shared_router.clone();
        let tuning = cache_tuning.clone();
        let supervisor = supervisor.clone();
        let portal_server = portal_server.clone();
        let home = home.clone();
        let port = port.clone();
        let zones = zones.clone();
        let dnssec_validate = dnssec_validate.clone();
        let recursive = recursive.clone();
        let bootstrap = bootstrap.clone();
        let bootstrap_wake = bootstrap_wake.clone();
        let pool_lock = pool_lock.clone();
        let rebuilds = rebuilds.clone();
        let forwarder = forwarder.clone();
        let forward_clients = clients.clone();
        let lists_for_upstream = lists.clone();
        // Mirror of the settings the engine was last reconfigured from. Seeded with
        // the startup settings (the engine above is already built from them), so the
        // first real change decides whether a rebuild is needed.
        let last_settings = std::sync::Mutex::new(settings.clone());
        let geo_blocker_live = geo_blocker.clone();
        config_store.on_change(move |settings| {
            // Cheap and idempotent, so applied on every save regardless of the
            // rebuild gate below: the encrypted-DNS listeners and the module web
            // server (and the DoT/DoH status flags) are driven by their own supervisors,
            // not the DNS policy engine. apply() is a no-op when the listener/cert
            // state is already current, so keeping them out of the heavy-rebuild
            // path lets a DoT/DoH toggle or a certificate switch take effect without
            // re-materializing the enabled feeds (millions of domains) for nothing.
            if let Some(supervisor) = &supervisor {
                supervisor.apply(&settings.encrypted_dns);
            }
            let portals_active = home.refresh(settings) | port.refresh();
            zones.refresh();
            if let Some(portal_server) = &portal_server {
                portal_server.apply(&settings.portal, portals_active);
            }
            publish_forwarding(&forwarder, settings, &forward_clients);

            // JustGeo: Config live aktualisieren (ArcSwap, kein Rebuild noetig).
            if let Some(gb) = &geo_blocker_live {
                let m = &settings.modules.just_geo;
                gb.publish(&GeoBlockConfig {
                    enabled: m.enabled,
                    countries: m.blocked_countries.clone(),
                    asns: Vec::new(),
                    allow_countries: m.allow_countries.clone(),
                    allow_asns: if m.allow_asns.is_empty() {
                        vec![13335, 15169, 20940, 16509, 8075]
                    } else {
                        m.allow_asns.clone()
                    },
                });
            }

            // The config store fires this on *every* save. The policy and phishing
            // rebuilds below re-materialize the enabled feeds (millions of domains)
            // from disk, so running them for a save that touches only a non-engine
            // field (backup target/status, webhook, metrics token, module toggle,
            // encrypted-DNS or portal settings) spikes memory for nothing —
            // enough to OOM a memory-tight node. Skip the whole rebuild unless a
            // field the live DNS engine actually reads changed.
            {
                let mut last = last_settings
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let needs_rebuild = !only_non_engine_fields_changed(&last, settings);
                *last = settings.clone();
                if !needs_rebuild {
                    return;
                }
            }
            {
                let _pool = pool_lock.lock().unwrap_or_else(PoisonError::into_inner);
                let upstreams = upstreams_for(settings, overridden, &pinned, &bootstrap);
                lists_for_upstream.set_upstream_hosts(upstream_host_names(&upstreams));
                router.store(Router::from_config_shared(
                    &upstreams,
                    dnssec_validate.clone(),
                    &recursive,
                ));
            }
            // Neue Hostnamen ohne IP: Bootstrap sofort.
            bootstrap_wake.notify_one();
            if !settings.recursive_enabled {
                // Abgeschaltet: offenes Problem schliessen, beim naechsten Einschalten frisch.
                recursive.reset();
            }
            tuning.store(Arc::new(cache_tuning_for(settings.speed_profile)));
            // Policies and the phishing detector (brands, modes, NRD on/off) are
            // queued for the rebuild thread, which reads the latest settings.
            rebuilds.request(Rebuild::POLICIES | Rebuild::PHISHING);
            info!(
                profile = ?settings.speed_profile,
                dnssec = dnssec_validate.load(Ordering::Relaxed),
                "settings applied: upstream pool and cache tuning, policy rebuild queued"
            );
        });
    }

    // Re-evaluate the schedules every minute and rebuild the policies when the set
    // of open windows changes, so a window opens and closes on its own.
    spawn_schedule_ticker(schedules.clone(), config_store.clone(), rebuilds.clone());

    // Plain UDP/TCP DNS and the web API run in the same process (the select!
    // below). By the time anyone can reach the diagnostics endpoint the plain
    // listeners are necessarily up, so mark them so here.
    status.set_plain_dns(true);

    // The optional bearer token that guards the Prometheus `/metrics` endpoint.
    // Unset (or blank) leaves the endpoint off entirely.
    let metrics_token: Option<Arc<str>> = env::var("JUSTDNS_METRICS_TOKEN")
        .ok()
        .filter(|token| !token.trim().is_empty())
        .map(Arc::from);

    // GeoDb ueber den Holder (fuer Pipeline + Web + Auto-Update).
    let geo: Option<Arc<justdns_geoip::GeoDb>> = geo_holder.as_ref().and_then(|h| h.get());
    if geo.is_some() {
        tracing::info!("geoip enrichment enabled");
    }

    // After the web layer mutates the certificate store (a renewal or a
    // regenerate), rebuild the live DoT/DoH and module web TLS configs so the
    // changed certificate is served without a restart.
    let cert_reload: Option<Arc<dyn Fn() + Send + Sync>> = match (&tls, &portal_server) {
        (None, None) => None,
        (tls, portal_server) => {
            let tls = tls.clone();
            let portal_server = portal_server.clone();
            let port = port.clone();
            Some(Arc::new(move || {
                port.reload_certs();
                if let Some(tls) = &tls {
                    let result = tls.reload();
                    if let Err(error) = &result {
                        error!(%error, "could not reload the DoT/DoH certificates");
                    }
                    liveness::global().set_error("tls", result.err().map(|e| e.to_string()));
                }
                if let Some(portal_server) = &portal_server {
                    portal_server.reload_cert();
                }
            }))
        }
    };

    spawn_startup_report(
        &config,
        &data_dir,
        status.clone(),
        config_store.clone(),
        version.clone(),
    );

    spawn_dns_selftest(config.listen);

    // JustZone: last-seen Flush alle 5 Minuten.
    {
        let zones_for_flush = zones.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(300));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                zones_for_flush.flush_last_seen();
            }
        });
    }

    // DHCP-Server: als Hintergrundtask starten wenn aktiviert. Der Listener
    // laeuft auf jedem Node, vergeben wird nur auf dem Hauptnode: den Riegel
    // setzt der Web-Server ueber set_serving.
    let dhcp_handle = {
        let dhcp = dhcp.clone();
        tokio::spawn(async move {
            if !dhcp.config().enabled {
                return;
            }
            // Eine Config von einem anderen Host kann hier nicht funktionieren.
            let net = justdns_dhcp::netmode::check();
            if net.blocked() {
                warn!(
                    "DHCP nicht gestartet: der Container laeuft im Bridge-Netz,                      Rundrufe erreichen ihn nicht. network_mode: host setzen."
                );
                return;
            }
            if dhcp.start().await {
                dhcp.run_loop().await;
            }
        })
    };

    tokio::select! {
        result = server.run(config.listen) => {
            if let Err(error) = result {
                error!(%error, "DNS server stopped");
                return ExitCode::FAILURE;
            }
        }
        result = justdns_web::serve(config.web_listen, store.clone(), config_store.clone(), blocker.clone(), lists.clone(), rewrites.clone(), clients.clone(), schedules.clone(), cache.clone(), users.clone(), sessions.clone(), audit.clone(), config.reports_path.clone(), certs.clone(), cert_reload.clone(), config.dot_listen.port(), config.doh_listen.port(), log_buffer.clone(), status.clone(), log_level.clone(), metrics_token.clone(), geo.clone(), geo_holder.clone(), shared_router.clone(), forwarder.clone(), sealer.clone(), home.clone(), port.clone(), zones.clone(), connect.clone(), acme.clone(), dhcp.clone(), speed.clone(), config.web_https_listen) => {
            if let Err(error) = result {
                error!(%error, "web server stopped");
                return ExitCode::FAILURE;
            }
        }
        _ = shutdown() => {
            info!("shutting down");
        }
        _ = justdns_web::support::await_restart() => {
            info!("restart requested, stopping for the supervisor to start us again");
            justdns_journal::info(justdns_journal::Area::System, "restart")
                .detail("requested from the web interface")
                .record();
        }
    }

    // DHCP-Server sauber stoppen und Leases speichern.
    dhcp.stop();
    dhcp_handle.abort();

    // JustZone: letzte Timestamps speichern.
    zones.flush_last_seen();

    // Release our handle and let the query-log writer flush its final batch.
    drop(store);
    let _ = tokio::time::timeout(Duration::from_secs(5), writer).await;

    run_guard.clean = true;
    ExitCode::SUCCESS
}

/// Marks the end of the run in the journal: clean stop or exit with an error.
struct RunGuard {
    clean: bool,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        if self.clean {
            justdns_web::support::mark_stopped();
        } else {
            justdns_web::support::mark_failed_exit();
        }
    }
}

/// Data folder before the configuration is parsed (support files only).
fn early_data_dir() -> PathBuf {
    env::var("JUSTDNS_DATA_DIR")
        .ok()
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// What a queued rebuild must redo. Requests OR together while one waits.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Rebuild(u8);

impl Rebuild {
    const POLICIES: Self = Self(1);
    const PHISHING: Self = Self(2);
    const IP_SETS: Self = Self(4);
    const ALL: Self = Self(7);

    fn has(self, part: Self) -> bool {
        self.0 & part.0 != 0
    }
}

impl std::ops::BitOr for Rebuild {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Everything a rebuild reads and republishes.
struct RebuildTargets {
    engine: Arc<PolicyEngine>,
    lists: ListStore,
    clients: ClientStore,
    schedules: ScheduleStore,
    config: ConfigStore,
    detector: Arc<PhishingDetector>,
    ip_blocker: Arc<IpBlocker>,
    ip_allower: Arc<IpBlocker>,
}

impl RebuildTargets {
    /// One rebuild pass, always from the latest settings.
    fn run(&self, work: Rebuild) {
        let settings = self.config.get();
        if work.has(Rebuild::POLICIES) {
            rebuild_policies(
                &self.engine,
                &self.lists,
                &self.clients,
                &self.schedules,
                &settings,
            );
        }
        if work.has(Rebuild::PHISHING) {
            configure_phishing(&self.detector, &settings, &self.lists);
        }
        if work.has(Rebuild::IP_SETS) {
            publish_ip_block(&self.ip_blocker, &self.lists);
            publish_ip_allow(&self.ip_allower, &self.lists);
        }
        // Old sets are dropped by now.
        release_freed_memory();
    }
}

/// Writes the startup report once the listeners had time to bind.
fn spawn_startup_report(
    config: &Config,
    data_dir: &Path,
    status: Arc<RuntimeStatus>,
    config_store: ConfigStore,
    version: String,
) {
    let listen = serde_json::json!({
        "dns": config.listen.to_string(),
        "web": config.web_listen.to_string(),
        "dot": config.dot_listen.to_string(),
        "doh": config.doh_listen.to_string(),
        "portalHttp": config.portal_http_listen.to_string(),
        "portalHttps": config.portal_https_listen.to_string(),
    });
    let data_dir = data_dir.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("startup-report".into())
        .spawn(move || {
            std::thread::sleep(STARTUP_REPORT_DELAY);
            let (udp, tcp, dot, doh) = status.listeners();
            let settings = config_store.get();
            let extra = serde_json::json!({
                "listen": listen,
                "listeners": { "udp": udp, "tcp": tcp, "dot": dot, "doh": doh },
                "dataDir": data_dir.display().to_string(),
                "dataFreeBytes": free_bytes(&data_dir),
                "modules": {
                    "dot": settings.encrypted_dns.dot_enabled,
                    "doh": settings.encrypted_dns.doh_enabled,
                },
            });
            justdns_web::support::write_startup_report(&version, extra);
        });
    if let Err(error) = spawned {
        warn!(%error, "startup report not written");
    }
}

/// Free space of the file system holding `path`.
fn free_bytes(path: &Path) -> Option<u64> {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: valid C string and out pointer.
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        (rc == 0).then(|| stat.f_bavail as u64 * stat.f_frsize as u64)
    }
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    {
        let _ = path;
        None
    }
}

/// glibc malloc: max. Arenen. Default 8 x Kerne, je Thread eigene Arena mit
/// eigenem freien Rest (Tokio-Worker, Blocking-Pool, DuckDB).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MALLOC_ARENA_MAX: i32 = 2;
/// Abstand fuer das periodische Zurueckgeben freier Heap-Seiten.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const HEAP_TRIM_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// Freier Heap, ab dem das periodische Trim laeuft.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const HEAP_TRIM_MIN_FREE: usize = 32 * 1024 * 1024;

/// Arenen begrenzen. `MALLOC_ARENA_MAX` bzw. `GLIBC_TUNABLES` mit `arena_max`
/// aus der Umgebung haben Vorrang.
fn tune_allocator() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if env::var_os("MALLOC_ARENA_MAX").is_none()
        && !env::var("GLIBC_TUNABLES").is_ok_and(|value| value.contains("arena_max"))
    {
        // SAFETY: vor dem ersten weiteren Thread, nur glibc-Parameter.
        unsafe {
            libc::mallopt(libc::M_ARENA_MAX, MALLOC_ARENA_MAX);
        }
    }
}

/// Periodisch `malloc_trim`: freie Seiten mitten im Heap (nach Abfrage-Spitzen,
/// Reports, Feed-Refresh) gehen an das OS zurueck.
fn spawn_heap_trim() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    tokio::spawn(async {
        let mut ticker = tokio::time::interval(HEAP_TRIM_INTERVAL);
        ticker.tick().await;
        loop {
            ticker.tick().await;
            // Nur bei viel freiem Heap: Trim haelt die Arena-Locks.
            // SAFETY: liest nur glibc-Statistik.
            let free = unsafe { libc::mallinfo2() }.fordblks;
            if free >= HEAP_TRIM_MIN_FREE {
                let _ = tokio::task::spawn_blocking(release_freed_memory).await;
            }
        }
    });
}

/// Hand freed heap back to the OS. glibc keeps it otherwise, so RAM stayed up
/// after switching large lists off until a restart.
fn release_freed_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: no arguments besides the pad size, only touches glibc's own arenas.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Coalescing queue in front of the single rebuild thread: requests made while a
/// rebuild runs merge into one follow-up pass, so at most one rebuild runs and
/// at most one waits.
struct RebuildQueue {
    pending: Mutex<Rebuild>,
    wake: Condvar,
}

impl RebuildQueue {
    /// Start the rebuild thread and return its queue.
    fn spawn(targets: RebuildTargets) -> Arc<Self> {
        let queue = Arc::new(Self {
            pending: Mutex::new(Rebuild::default()),
            wake: Condvar::new(),
        });
        let worker = queue.clone();
        liveness::spawn_supervised(REBUILD_TASK, Some(REBUILD_STALE_AFTER), move || {
            move || {
                let Some(work) = worker.take(REBUILD_IDLE_TICK) else {
                    return;
                };
                let started = std::time::Instant::now();
                let done = liveness::run_guarded(REBUILD_TASK, || targets.run(work));
                let error = done
                    .is_none()
                    .then(|| "rebuild panicked, see the log".to_owned());
                let outcome = if error.is_some() {
                    justdns_journal::Outcome::Fail
                } else {
                    justdns_journal::Outcome::Ok
                };
                liveness::global().set_error(REBUILD_TASK, error);
                justdns_journal::entry(justdns_journal::Area::Policy, "rebuild", outcome)
                    .detail(format!("{work:?}"))
                    .took(started)
                    .record();
                info!(
                    ?work,
                    took_ms = started.elapsed().as_millis() as u64,
                    "policy rebuild done"
                );
            }
        });
        queue
    }

    /// Queue `work`; returns at once.
    fn request(&self, work: Rebuild) {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        *pending = *pending | work;
        drop(pending);
        self.wake.notify_one();
    }

    /// Wait up to `timeout` for work and take all of it.
    fn take(&self, timeout: Duration) -> Option<Rebuild> {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if *pending == Rebuild::default() {
            pending = self
                .wake
                .wait_timeout(pending, timeout)
                .map(|(guard, _)| guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner().0);
        }
        let work = std::mem::take(&mut *pending);
        (work != Rebuild::default()).then_some(work)
    }
}

/// Whether `next` differs from `prev` only in fields the live DNS engine never
/// reads: the off-box backup target and its run-status, the alert webhook, and
/// the metrics-endpoint token. A change confined to these needs none of the
/// router / policy / phishing rebuilds, which re-materialize the enabled feed
/// sets (millions of domains) from disk and would otherwise let a frequent
/// admin-only save (a backup run records its status through the same config save)
/// spike a memory-tight node into OOM.
fn only_non_engine_fields_changed(prev: &Settings, next: &Settings) -> bool {
    let mut probe = prev.clone();
    probe.backup_sync = next.backup_sync.clone();
    probe.notifications = next.notifications.clone();
    probe.metrics_token = next.metrics_token.clone();
    // The feature modules drive their own supervisor (started/stopped separately,
    // before this check), not the DNS policy engine, so a module toggle or a chaff
    // intensity change must not force the heavy rebuild either.
    probe.modules = next.modules.clone();
    // The encrypted-DNS listeners and the module web server are reconciled by their
    // own supervisors (applied before this check), not by the DNS policy engine, so a
    // DoT/DoH toggle, certificate switch or hostname edit must not force the heavy
    // feed rebuild either.
    probe.encrypted_dns = next.encrypted_dns.clone();
    probe.portal = next.portal.clone();
    // Forwarding rules are published on their own (cheap table swap).
    probe.forwarding = next.forwarding.clone();
    &probe == next
}

/// Publish the Conditional Forwarding table from the settings and devices.
fn publish_forwarding(forwarder: &Forwarder, settings: &Settings, clients: &ClientStore) {
    forwarder.publish(
        &settings.forwarding.rules,
        settings.modules.conditional_forwarding.enabled,
        clients.snapshot(),
    );
}

/// Rebuild the per-client policies for the current stores, folding in the
/// schedules that are open right now (evaluated in the configured time zone).
fn rebuild_policies(
    engine: &PolicyEngine,
    lists: &ListStore,
    clients: &ClientStore,
    schedules: &ScheduleStore,
    settings: &Settings,
) {
    let snapshot = schedules.view();
    let tz = justdns_schedule::parse_tz(&settings.timezone);
    let active = justdns_schedule::active_now(&snapshot, tz);
    policy::rebuild(engine, lists, clients, settings, &active);
}

/// (Re)build the phishing detector from the current settings and the resolved
/// newly-registered-domain warn set, so a change to either takes effect on the
/// next query without a restart. The warn set is the union of the enabled warn
/// feeds; it never enters the blocking policy.
fn configure_phishing(detector: &PhishingDetector, settings: &Settings, lists: &ListStore) {
    let nrd = lists.resolved().warn;
    detector.configure(phishing_config(&settings.phishing, nrd));
}

/// (Re)build the response-IP block set from the enabled IP feeds and publish it,
/// so a change to the IP lists takes effect on the next answer without a restart.
/// The set is the union of the enabled IP feeds; it is global and checked against
/// resolver answers, never against query names.
fn publish_ip_block(ip_blocker: &IpBlocker, lists: &ListStore) {
    ip_blocker.publish(lists.resolved().ip_block);
}

/// Publish the answer-IP allow set that overrides the response-IP block: the
/// built-in CDN allowlist, always active and not user-editable. Global, like the
/// block set.
fn publish_ip_allow(ip_allower: &IpBlocker, lists: &ListStore) {
    ip_allower.publish(lists.resolved().ip_allow);
}

/// Map the stored phishing settings plus the warn set into the detector's config.
fn phishing_config(phishing: &justdns_config::Phishing, nrd: Arc<DomainSet>) -> PhishingConfig {
    let mode = |mode: justdns_config::PhishingMode| match mode {
        justdns_config::PhishingMode::Warn => PhishingMode::Warn,
        justdns_config::PhishingMode::Block => PhishingMode::Block,
    };
    PhishingConfig {
        enabled: phishing.enabled,
        homoglyph_mode: mode(phishing.homoglyph_mode),
        nrd_enabled: phishing.nrd_enabled,
        nrd_mode: mode(phishing.nrd_mode),
        extra_brands: phishing.brands.clone(),
        disabled_builtin: phishing.disabled_builtin_brands.clone(),
        nrd,
    }
}

/// Start the background task that re-evaluates the schedules each minute. When the
/// set of open windows changes, it queues a policy rebuild so a window takes
/// effect (and lifts) on its own, without an edit to trigger a rebuild.
fn spawn_schedule_ticker(
    schedules: ScheduleStore,
    config: ConfigStore,
    rebuilds: Arc<RebuildQueue>,
) {
    const NAME: &str = "schedule-ticker";
    liveness::global().register(NAME, Some(LOOP_STALE_AFTER));
    tokio::spawn(async move {
        // Align to the next minute so windows open and close close to HH:MM.
        tokio::time::sleep(Duration::from_secs(seconds_to_next_minute())).await;
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        // Seed with the windows already open (startup rebuilt with them), so the
        // first tick only rebuilds once something actually changes.
        let mut last = {
            let tz = justdns_schedule::parse_tz(&config.get().timezone);
            justdns_schedule::active_ids_now(&schedules.view(), tz)
        };
        loop {
            ticker.tick().await;
            // Cheap (no rebuild here), so it runs inline under a panic guard.
            let changed = liveness::run_guarded(NAME, || {
                let tz = justdns_schedule::parse_tz(&config.get().timezone);
                let now_ids = justdns_schedule::active_ids_now(&schedules.view(), tz);
                (now_ids != last).then_some(now_ids)
            });
            if let Some(Some(now_ids)) = changed {
                last = now_ids;
                rebuilds.request(Rebuild::POLICIES);
                info!(
                    open = last.len(),
                    "schedule windows changed; policy rebuild queued"
                );
            }
            liveness::global().tick(NAME);
        }
    });
}
/// Seconds until the next wall-clock minute boundary, to align the schedule ticker.
fn seconds_to_next_minute() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    60 - (secs % 60)
}

/// Start the background task that re-downloads the subscribed feeds: once after
/// a short delay, then on a long interval. A feed that failed is retried on its
/// own with backoff ([`FEED_RETRY_BACKOFF`]) until it succeeds or the next full
/// pass is due. The download is synchronous, so each pass runs on the blocking
/// pool.
fn spawn_feed_refresh(lists: ListStore, status: Arc<RuntimeStatus>) {
    const NAME: &str = "feed-refresh";
    liveness::global().register(NAME, None);
    tokio::spawn(async move {
        tokio::time::sleep(FEED_REFRESH_DELAY).await;
        let mut next_full = tokio::time::Instant::now();
        let mut failed: Vec<String> = Vec::new();
        let mut retry = 0usize;
        loop {
            let worker = lists.clone();
            let full = tokio::time::Instant::now() >= next_full;
            let pass = if full {
                next_full = tokio::time::Instant::now() + FEED_REFRESH_INTERVAL;
                retry = 0;
                tokio::task::spawn_blocking(move || worker.refresh_all()).await
            } else {
                let ids = std::mem::take(&mut failed);
                tokio::task::spawn_blocking(move || {
                    ids.iter()
                        .filter_map(|id| worker.refresh_subscription(id))
                        .collect::<Vec<_>>()
                })
                .await
            };
            match pass {
                Ok(outcomes) => {
                    log_feed_outcomes(&outcomes, full);
                    failed = outcomes
                        .iter()
                        .filter(|outcome| outcome.error.is_some())
                        .map(|outcome| outcome.id.clone())
                        .collect();
                    let error = (!failed.is_empty())
                        .then(|| format!("{} of {} feeds failed", failed.len(), outcomes.len()));
                    status.record_feed_refresh(error);
                }
                Err(error) => {
                    warn!(%error, "feed refresh task panicked");
                    justdns_journal::fail(justdns_journal::Area::Lists, "refresh")
                        .detail(format!("refresh task panicked: {error}"))
                        .record();
                    status.record_feed_refresh(Some(error.to_string()));
                }
            }
            liveness::global().tick(NAME);
            let until_full = next_full.saturating_duration_since(tokio::time::Instant::now());
            let wait = if failed.is_empty() {
                until_full
            } else {
                let backoff = FEED_RETRY_BACKOFF[retry.min(FEED_RETRY_BACKOFF.len() - 1)];
                retry += 1;
                info!(failed = failed.len(), retry_in = ?backoff, "retrying failed feeds");
                backoff.min(until_full)
            };
            tokio::time::sleep(wait).await;
        }
    });
}

/// Background task: periodically refresh custom lists subscribed via URL.
/// Runs every 6 hours, offset from the feed refresh by 2 minutes.
fn spawn_custom_list_refresh(lists: ListStore) {
    const NAME: &str = "custom-list-refresh";
    const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
    const DELAY: Duration = Duration::from_secs(2 * 60);
    liveness::global().register(NAME, None);
    tokio::spawn(async move {
        tokio::time::sleep(DELAY).await;
        loop {
            let worker = lists.clone();
            let pass = tokio::task::spawn_blocking(move || {
                worker.refresh_all_custom_list_subscriptions()
            })
            .await;
            match pass {
                Ok(results) => {
                    for (id, result) in &results {
                        match result {
                            Ok(r) => {
                                if r.added > 0 || r.removed > 0 {
                                    info!(list = %id, added = r.added, removed = r.removed, kept_local = r.kept_local, "custom list refreshed");
                                }
                            }
                            Err(e) => {
                                warn!(list = %id, error = %e, "custom list refresh failed");
                            }
                        }
                    }
                }
                Err(e) => {
                    warn!(%e, "custom list refresh task panicked");
                }
            }
            liveness::global().tick(NAME);
            tokio::time::sleep(INTERVAL).await;
        }
    });
}

/// Background task: check daily whether the GeoIP databases are stale
/// (file age > 45 days) and reload after an external update replaced the files.
fn spawn_geoip_refresh(holder: Arc<justdns_geoip::GeoDbHolder>) {
    use std::time::Duration;
    const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 3600);
    const INITIAL_DELAY: Duration = Duration::from_secs(60);
    tokio::spawn(async move {
        tokio::time::sleep(INITIAL_DELAY).await;
        loop {
            let status = holder.status();
            if status.stale {
                info!(
                    age_days = status.file_age_days,
                    "geoip database is stale (>{} days)", 45
                );
            }
            // Reload picks up replaced files (new inode from atomic rename).
            if let Err(e) = holder.reload() {
                warn!(error = %e, "geoip reload failed");
            }
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

/// Log one refresh pass, warning on failures and on a sharp shrink.
fn log_feed_outcomes(outcomes: &[justdns_lists::RefreshOutcome], full: bool) {
    if outcomes.is_empty() {
        return;
    }
    let failed = outcomes.iter().filter(|o| o.error.is_some()).count();
    info!(
        feeds = outcomes.len(),
        failed, full, "refreshed subscribed lists"
    );
    for outcome in outcomes {
        match (&outcome.error, outcome.count) {
            (Some(error), _) => {
                warn!(id = %outcome.id, error = %error, "feed refresh failed");
                justdns_journal::fail(justdns_journal::Area::Lists, "feed")
                    .key(outcome.id.clone())
                    .detail(format!("{}: {error}", outcome.id))
                    .force()
                    .record();
            }
            (None, Some(entries)) => {
                info!(
                    id = %outcome.id,
                    entries,
                    previous = ?outcome.previous,
                    took_ms = ?outcome.duration_ms,
                    "feed refreshed"
                );
                // One event per feed and refresh, shrink as warning of the same action.
                let shrank = outcome
                    .previous
                    .filter(|previous| feed_shrank(*previous, entries));
                let entry = match shrank {
                    Some(previous) => {
                        warn!(
                            id = %outcome.id,
                            entries,
                            previous,
                            "feed shrank sharply; the source may be broken"
                        );
                        justdns_journal::warn(justdns_journal::Area::Lists, "feed")
                            .detail(format!(
                                "{}: {previous} -> {entries} entries, shrank sharply",
                                outcome.id
                            ))
                            .force()
                    }
                    None => justdns_journal::ok(justdns_journal::Area::Lists, "feed")
                        .detail(format!("{}: {entries} entries", outcome.id)),
                };
                let entry = entry.key(outcome.id.clone()).force();
                match outcome.duration_ms {
                    Some(ms) => entry.ms(ms).record(),
                    None => entry.record(),
                }
            }
            (None, None) => {}
        }
    }
}
/// Build the `tracing` subscriber: stdout + in-memory ring (live level), and
/// unless disabled an hourly file on the data volume, `retention` files kept.
/// File gets its own, more verbose filter. Returns the ring, the flush guard
/// of the file writer and the level control.
fn init_tracing(
    to_file: bool,
    dir: &str,
    retention: usize,
) -> (LogBuffer, Option<WorkerGuard>, Arc<LogLevelControl>) {
    // Explicit RUST_LOG wins, label "custom".
    let env_value = env::var("RUST_LOG").ok().filter(|value| !value.is_empty());
    let live_filter = env_value
        .as_deref()
        .and_then(|value| EnvFilter::try_new(value).ok())
        .unwrap_or_else(|| {
            EnvFilter::new(justdns_web::filter_spec("normal").unwrap_or_else(|_| "info".to_owned()))
        });
    // File keeps its own spec, also with RUST_LOG set.
    let file_spec = format!("{FILE_LOG_SPEC},{}", justdns_web::QUIET_DEPS);
    let buffer = LogBuffer::new(LOG_RING_CAPACITY);

    let (live_layer, live_handle) = tracing_subscriber::reload::Layer::new(live_filter);
    let (file_filter, file_handle) =
        tracing_subscriber::reload::Layer::new(EnvFilter::new(&file_spec));

    // Optional file sink: on error carry on with stdout + ring.
    let (file_layer, guard): (
        Option<Box<dyn Layer<Registry> + Send + Sync>>,
        Option<WorkerGuard>,
    ) = if to_file {
        match tracing_appender::rolling::Builder::new()
            .rotation(tracing_appender::rolling::Rotation::HOURLY)
            .filename_prefix("justdns")
            .filename_suffix("log")
            .max_log_files(retention.max(1))
            .build(dir)
        {
            Ok(appender) => {
                // Small queue: bounded memory when the disk stalls.
                let (writer, guard) = tracing_appender::non_blocking::NonBlockingBuilder::default()
                    .buffered_lines_limit(8_192)
                    .lossy(true)
                    .finish(appender);
                let layer = tracing_subscriber::fmt::layer()
                    .with_ansi(false)
                    .with_writer(writer)
                    .with_filter(file_filter)
                    .boxed();
                (Some(layer), Some(guard))
            }
            Err(error) => {
                eprintln!("could not open the diagnostic log directory {dir:?}: {error}");
                (None, None)
            }
        }
    } else {
        (None, None)
    };

    // No file layer: its filter is gone, reloads would fail.
    let file_handle = file_layer.is_some().then_some(file_handle);
    // Per-layer filters: file stays verbose while stdout + ring follow the UI level.
    tracing_subscriber::registry()
        .with(file_layer)
        .with(
            tracing_subscriber::fmt::layer()
                .and_then(RingLayer::new(buffer.clone()))
                .with_filter(live_layer),
        )
        .init();

    let initial = if env_value.is_some() {
        "custom"
    } else {
        "normal"
    };
    let normal_spec = justdns_web::filter_spec("normal").unwrap_or_default();
    let log_level = LogLevelControl::new(
        initial,
        Box::new(move |spec| {
            let filter = EnvFilter::try_new(spec).map_err(|error| error.to_string())?;
            live_handle
                .reload(filter)
                .map_err(|error| error.to_string())?;
            // File never drops below its own spec.
            let file = if spec == normal_spec {
                file_spec.as_str()
            } else {
                spec
            };
            let Some(file_handle) = &file_handle else {
                return Ok(());
            };
            let filter = EnvFilter::try_new(file).map_err(|error| error.to_string())?;
            file_handle
                .reload(filter)
                .map_err(|error| error.to_string())
        }),
    );

    (buffer, guard, log_level)
}

/// Whether a `JUSTDNS_SYSLOG` value switches the rotating file sink off. The
/// in-memory ring (and stdout) stay regardless.
fn syslog_disabled(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "0" | "off" | "false" | "no"
    )
}

/// Keep the upstream connections warm: prime them right away, then re-ping on an
/// interval short enough to stay under typical DoT/DoH idle timeouts, so a cache
/// miss rides an already-open session instead of paying a cold handshake. Each
/// tick warms whichever router is current, so a reconfigured pool is primed too.
fn spawn_upstream_keepalive(router: SharedRouter) {
    const NAME: &str = "upstream-keepalive";
    liveness::global().register(NAME, Some(LOOP_STALE_AFTER));
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(UPSTREAM_KEEPALIVE_INTERVAL);
        let mut backoff = Duration::from_secs(1);
        loop {
            // The first tick fires at once, so the pool is primed right away.
            ticker.tick().await;
            // Own task per round, so a panic is caught here and the loop goes on.
            let current = router.current();
            // Bounded, so one hung upstream cannot stall the loop.
            let round = async move {
                // Runde ueber Zeitgrenze: Stand bleibt (kein falsches "fail").
                if let Ok(answered) =
                    tokio::time::timeout(KEEPALIVE_ROUND_TIMEOUT, current.warm()).await
                {
                    liveness::global().set_upstream(answered);
                }
            };
            match tokio::spawn(round).await {
                Ok(()) => backoff = Duration::from_secs(1),
                Err(error) => {
                    error!(task = NAME, %error, "upstream keepalive round failed; continuing");
                    tokio::time::sleep(backoff).await;
                    backoff = liveness::next_backoff(backoff);
                }
            }
            liveness::global().tick(NAME);
        }
    });
}
/// DNS-Selbsttest: fragt die eigenen Listener per UDP und TCP. Bleibt die
/// Antwort aus, faellt `/api/health` (Komponente `dns`), Docker meldet den
/// Container als unhealthy und der Updater rollt zurueck.
fn spawn_dns_selftest(listen: std::net::SocketAddr) {
    use justdns_dns::selftest::{self, Outcome, Tracker};
    const NAME: &str = "dns";
    const FIRST_PROBE: Duration = Duration::from_secs(3);
    const INTERVAL: Duration = Duration::from_secs(10);
    tokio::spawn(async move {
        tokio::time::sleep(FIRST_PROBE).await;
        let mut tracker = Tracker::default();
        let mut reported_down = false;
        loop {
            let outcome = selftest::probe(listen).await;
            let down = tracker.record(outcome == Outcome::Ok);
            liveness::global().set_down(NAME, down);
            if down != reported_down {
                reported_down = down;
                let detail = match &outcome {
                    Outcome::Failed(reason) => {
                        format!("DNS listener {listen} not answering: {reason}")
                    }
                    Outcome::Ok => format!("DNS listener {listen} answering again"),
                };
                if down {
                    error!(%listen, %detail, "DNS self-test failed");
                } else {
                    info!(%listen, "DNS self-test ok again");
                }
                justdns_journal::transition(
                    justdns_journal::Area::Dns,
                    "selftest",
                    !down,
                    "selftest",
                    detail,
                );
            }
            tokio::time::sleep(INTERVAL).await;
        }
    });
}

/// Map the dashboard's upstream-selection mode to the DNS core's own enum.
fn to_dns_mode(mode: justdns_config::UpstreamMode) -> justdns_dns::upstream::UpstreamMode {
    use justdns_config::UpstreamMode as Ui;
    use justdns_dns::upstream::UpstreamMode as Dns;
    match mode {
        Ui::Racing => Dns::Racing,
        Ui::Fallback => Dns::Fallback,
        Ui::Balanced => Dns::LoadBalanced,
        Ui::Rules => Dns::RuleBased,
    }
}

/// The resolvers a speed profile uses, over DoT. The encryption toggle may
/// switch these to plaintext and the mode decides how they are combined; here
/// we only choose the servers: EU-first privacy, a balanced mix, or the fastest.
fn profile_resolvers(profile: SpeedProfile) -> Vec<Upstream> {
    match profile {
        // Privacy first: DNS4EU Protective and Quad9, both no-log EU/CH resolvers.
        SpeedProfile::Privacy => vec![
            Upstream::dot(IpAddr::from([86, 54, 11, 1]), "protective.joindns4.eu"),
            Upstream::dot(IpAddr::from([9, 9, 9, 9]), "dns.quad9.net"),
        ],
        // A balanced mix: DNS4EU Protective paired with Cloudflare.
        SpeedProfile::Balanced => vec![
            Upstream::dot(IpAddr::from([86, 54, 11, 1]), "protective.joindns4.eu"),
            Upstream::dot(IpAddr::from([1, 1, 1, 1]), "cloudflare-dns.com"),
        ],
        // The fastest public resolvers: Cloudflare and Google.
        SpeedProfile::Speed => vec![
            Upstream::dot(IpAddr::from([1, 1, 1, 1]), "cloudflare-dns.com"),
            Upstream::dot(IpAddr::from([8, 8, 8, 8]), "dns.google"),
        ],
    }
}

/// The cache tuning a speed profile stands for.
fn cache_tuning_for(profile: SpeedProfile) -> CacheTuning {
    match profile {
        SpeedProfile::Privacy => CacheTuning::privacy(),
        SpeedProfile::Balanced => CacheTuning::balanced(),
        SpeedProfile::Speed => CacheTuning::speed(),
    }
}

/// Hostname -> per Bootstrap aufgeloeste IPs (eigene DoT/DoH ohne IP).
type Bootstrap = Arc<RwLock<HashMap<String, Vec<IpAddr>>>>;

/// Max. IPs je Bootstrap-Hostname.
const BOOTSTRAP_MAX_IPS: usize = 2;

/// Hostname normalisiert (klein, ohne Punkt am Ende), `None` wenn leer.
fn bootstrap_key(name: Option<&str>) -> Option<String> {
    let name = name?.trim().trim_end_matches('.').to_ascii_lowercase();
    (!name.is_empty()).then_some(name)
}

/// Turn one hand-entered resolver into upstreams, or none when it does not
/// make sense: an address that will not parse, or DoT/DoH without a
/// certificate name (TLS cannot verify a nameless host). DoT/DoH ohne IP:
/// Adressen aus `resolved` (Bootstrap), noch unbekannt = uebersprungen.
fn map_custom(entry: &CustomUpstream, resolved: &HashMap<String, Vec<IpAddr>>) -> Vec<Upstream> {
    let typed = entry.address.trim();
    let build = |address: IpAddr| -> Option<Upstream> {
        let mut upstream = match entry.transport {
            CustomTransport::Plain => Upstream::plain(address),
            CustomTransport::Dot | CustomTransport::Doh => {
                let name = entry.server_name.as_deref().map(str::trim).unwrap_or("");
                if name.is_empty() {
                    return None;
                }
                match entry.transport {
                    CustomTransport::Doh => Upstream::doh(address, name).with_doh_path(
                        entry
                            .path
                            .as_deref()
                            .map(str::trim)
                            .filter(|p| valid_doh_path(p))
                            .map(str::to_owned),
                    ),
                    _ => Upstream::dot(address, name),
                }
            }
        };
        if let Some(port) = entry.port {
            upstream.port = port;
        }
        Some(upstream)
    };
    if let Ok(address) = typed.parse::<IpAddr>() {
        return build(address).into_iter().collect();
    }
    if !typed.is_empty() || entry.transport == CustomTransport::Plain {
        return Vec::new();
    }
    let Some(key) = bootstrap_key(entry.server_name.as_deref()) else {
        return Vec::new();
    };
    // Servername ist selbst eine IP: kein Bootstrap noetig.
    if let Ok(address) = key.parse::<IpAddr>() {
        return build(address).into_iter().collect();
    }
    resolved
        .get(&key)
        .map(|ips| ips.iter().filter_map(|ip| build(*ip)).collect())
        .unwrap_or_default()
}

/// Eigener DoH-Pfad: beginnt mit `/`, nicht nur `/`, max. 128 Zeichen, ohne
/// Leer-/Steuerzeichen (wie beim Weiterleitungs-Test).
fn valid_doh_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path.len() <= 128
        && !path.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Hostnamen eigener DoT/DoH-Upstreams ohne IP.
fn bootstrap_hosts(settings: &Settings) -> Vec<String> {
    if !settings.custom_upstreams_enabled {
        return Vec::new();
    }
    let mut hosts: Vec<String> = settings
        .custom_upstreams
        .iter()
        .filter(|e| e.transport != CustomTransport::Plain && e.address.trim().is_empty())
        .filter_map(|e| bootstrap_key(e.server_name.as_deref()))
        .filter(|host| host.parse::<IpAddr>().is_err())
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

/// Profil- bzw. gepinnte Resolver mit Verschluesselungs-Schalter.
fn default_pool(settings: &Settings, overridden: bool, pinned: &[Upstream]) -> Vec<Upstream> {
    let base: Vec<Upstream> = if overridden {
        pinned.to_vec()
    } else {
        profile_resolvers(settings.speed_profile)
    };
    base.iter()
        .map(|upstream| upstream.with_encryption(settings.encrypt_upstream))
        .collect()
}

struct UpstreamBootstrap {
    config_store: ConfigStore,
    router: SharedRouter,
    bootstrap: Bootstrap,
    wake: Arc<tokio::sync::Notify>,
    pool_lock: Arc<Mutex<()>>,
    dnssec_validate: Arc<AtomicBool>,
    recursive: Arc<justdns_dns::recursive::RecursiveClient>,
    overridden: bool,
    pinned: Vec<Upstream>,
}

/// Bootstrap-Erneuerung, wenn alles aufgeloest ist.
const BOOTSTRAP_REFRESH: Duration = Duration::from_secs(30 * 60);
/// Erster neuer Versuch, solange ein Hostname offen ist (verdoppelt bis Refresh).
const BOOTSTRAP_RETRY: Duration = Duration::from_secs(30);

/// Loest Hostnamen eigener DoT/DoH-Upstreams ueber die Profil-Resolver auf
/// (nie ueber den Upstream selbst), baut den Router bei Aenderung neu.
fn spawn_upstream_bootstrap(task: UpstreamBootstrap) {
    tokio::spawn(async move {
        let mut retry = BOOTSTRAP_RETRY;
        loop {
            let settings = task.config_store.get();
            let hosts = bootstrap_hosts(&settings);
            let mut pending = false;
            if !hosts.is_empty() {
                let resolver = Router::from_config(
                    &UpstreamConfig {
                        mode: DnsUpstreamMode::Racing,
                        upstreams: default_pool(&settings, task.overridden, &task.pinned),
                        rules: Vec::new(),
                        recursive: None,
                    },
                    Arc::new(AtomicBool::new(false)),
                );
                let old = task
                    .bootstrap
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                let mut next = HashMap::new();
                for host in &hosts {
                    // AAAA nur ohne A (IPv6-Erreichbarkeit unbekannt).
                    let mut ips = lookup_ips(&resolver, host, false).await;
                    if ips.is_empty() {
                        ips = lookup_ips(&resolver, host, true).await;
                    }
                    // Stabile Reihenfolge, sonst Umbau bei rotierenden Antworten.
                    ips.sort();
                    ips.dedup();
                    ips.truncate(BOOTSTRAP_MAX_IPS);
                    if ips.is_empty() {
                        pending = true;
                        warn!(host = %host, "upstream bootstrap: hostname not resolved");
                        // Alter Stand bleibt, besser als gar keiner.
                        if let Some(prev) = old.get(host) {
                            next.insert(host.clone(), prev.clone());
                        }
                    } else {
                        next.insert(host.clone(), ips);
                    }
                }
                if next != old {
                    info!(hosts = ?next, "upstream bootstrap: addresses changed, rebuilding pool");
                    let _pool = task
                        .pool_lock
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    *task
                        .bootstrap
                        .write()
                        .unwrap_or_else(PoisonError::into_inner) = next;
                    // Aktuelle Settings, nicht der Stand vom Rundenbeginn.
                    let current = task.config_store.get();
                    task.router.store(Router::from_config_shared(
                        &upstreams_for(&current, task.overridden, &task.pinned, &task.bootstrap),
                        task.dnssec_validate.clone(),
                        &task.recursive,
                    ));
                }
            }
            let wait = if pending {
                let wait = retry;
                retry = (retry * 2).min(BOOTSTRAP_REFRESH);
                wait
            } else {
                retry = BOOTSTRAP_RETRY;
                BOOTSTRAP_REFRESH
            };
            tokio::select! {
                () = task.wake.notified() => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    });
}

/// The upstream pool to run for `settings`. The user's own resolvers win when
/// that switch is on and at least one entry is valid; otherwise the explicitly
/// pinned env resolvers (`JUSTDNS_UPSTREAMS`) or the profile's resolvers are
/// used, with the encryption toggle choosing DoT vs plaintext. The mode always
/// chooses how the resolvers are combined.
fn upstreams_for(
    settings: &Settings,
    overridden: bool,
    pinned: &[Upstream],
    bootstrap: &Bootstrap,
) -> UpstreamConfig {
    let mut config = forward_upstreams(settings, overridden, pinned, bootstrap);
    // Rekursiv: Upstream-Liste bleibt nur als Fallback-Pool.
    if settings.recursive_enabled {
        config.recursive = Some(justdns_dns::upstream::RecursiveMode {
            fallback: settings.recursive_fallback,
        });
    }
    config
}

/// Hostnamen aller verschluesselten Upstreams (DoT/DoH) und Domain-Regeln.
fn upstream_host_names(config: &UpstreamConfig) -> Vec<String> {
    let mut names: Vec<String> = config
        .upstreams
        .iter()
        .chain(config.rules.iter().map(|r| &r.upstream))
        .filter_map(|u| u.server_name().map(str::to_owned))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Upstream-Pool fuer die Weiterleitung (ohne rekursiven Modus).
fn forward_upstreams(
    settings: &Settings,
    overridden: bool,
    pinned: &[Upstream],
    bootstrap: &Bootstrap,
) -> UpstreamConfig {
    let mode = to_dns_mode(settings.upstream_mode);

    if settings.custom_upstreams_enabled {
        let resolved = bootstrap.read().unwrap_or_else(PoisonError::into_inner);
        let custom: Vec<Upstream> = settings
            .custom_upstreams
            .iter()
            .flat_map(|entry| map_custom(entry, &resolved))
            .collect();
        // Only replace the defaults once there is something usable, so an empty
        // or still-being-typed list never leaves the resolver with no upstream.
        if !custom.is_empty() {
            return UpstreamConfig {
                mode,
                upstreams: custom,
                rules: Vec::new(),
                recursive: None,
            };
        }
    }

    UpstreamConfig {
        mode,
        upstreams: default_pool(settings, overridden, pinned),
        rules: Vec::new(),
        recursive: None,
    }
}

/// Resolve when the process is asked to stop: SIGTERM from `docker stop`, or
/// Ctrl-C from an interactive run.
async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};

        let mut term = match signal(SignalKind::terminate()) {
            Ok(term) => term,
            Err(error) => {
                // Still stop on Ctrl-C instead of shutting down at once.
                error!(%error, "cannot listen for SIGTERM; only Ctrl-C stops the server");
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }

    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom(address: &str, transport: CustomTransport, name: Option<&str>) -> CustomUpstream {
        CustomUpstream {
            address: address.to_owned(),
            port: None,
            transport,
            server_name: name.map(str::to_owned),
            path: None,
        }
    }

    #[test]
    fn custom_upstream_without_ip_uses_bootstrap_addresses() {
        let mut resolved = HashMap::new();
        resolved.insert(
            "dns.example.net".to_owned(),
            vec![IpAddr::from([192, 0, 2, 1]), IpAddr::from([192, 0, 2, 2])],
        );
        let mut doh = custom("", CustomTransport::Doh, Some("DNS.Example.net."));
        doh.path = Some("/custom".to_owned());
        doh.port = Some(8443);
        let pool = map_custom(&doh, &resolved);
        assert_eq!(pool.len(), 2, "eine Upstream-Instanz je IP");
        assert_eq!(pool[0].port, 8443);
        assert_eq!(
            pool[0].transport,
            justdns_dns::upstream::Transport::Doh {
                server_name: "DNS.Example.net.".to_owned(),
                path: Some("/custom".to_owned()),
            }
        );
        // Noch nicht aufgeloest: uebersprungen.
        assert!(
            map_custom(
                &custom("", CustomTransport::Dot, Some("other.example")),
                &resolved
            )
            .is_empty()
        );
        // Klartext ohne IP und Unsinn bleiben ungueltig.
        assert!(map_custom(&custom("", CustomTransport::Plain, None), &resolved).is_empty());
        assert!(
            map_custom(
                &custom(
                    "dns.example.net",
                    CustomTransport::Dot,
                    Some("dns.example.net")
                ),
                &resolved
            )
            .is_empty()
        );
        // IP als Servername: direkt.
        assert_eq!(
            map_custom(
                &custom("", CustomTransport::Dot, Some("192.0.2.9")),
                &resolved
            )
            .len(),
            1
        );
        // Feste IP gewinnt.
        let fixed = map_custom(
            &custom("9.9.9.9", CustomTransport::Dot, Some("dns.quad9.net")),
            &resolved,
        );
        assert_eq!(fixed.len(), 1);
        assert_eq!(fixed[0].address, IpAddr::from([9, 9, 9, 9]));
    }

    #[test]
    fn doh_path_rules_match_the_forward_test() {
        assert!(valid_doh_path("/dns-query"));
        assert!(!valid_doh_path("/"));
        assert!(!valid_doh_path("dns-query"));
        assert!(!valid_doh_path("/a b"));
        assert!(!valid_doh_path(&format!("/{}", "a".repeat(128))));
        let mut doh = custom("9.9.9.9", CustomTransport::Doh, Some("dns.quad9.net"));
        doh.path = Some("/".to_owned());
        assert_eq!(
            map_custom(&doh, &HashMap::new())[0].transport,
            justdns_dns::upstream::Transport::Doh {
                server_name: "dns.quad9.net".to_owned(),
                path: None,
            },
            "nur / = Standardpfad"
        );
    }

    #[test]
    fn bootstrap_hosts_lists_only_encrypted_entries_without_ip() {
        let mut settings = Settings {
            custom_upstreams_enabled: true,
            custom_upstreams: vec![
                custom("", CustomTransport::Doh, Some("B.example.")),
                custom("", CustomTransport::Dot, Some("b.example")),
                custom("9.9.9.9", CustomTransport::Dot, Some("dns.quad9.net")),
                custom("", CustomTransport::Plain, None),
                custom("", CustomTransport::Dot, Some("  ")),
            ],
            ..Default::default()
        };
        assert_eq!(bootstrap_hosts(&settings), vec!["b.example".to_owned()]);
        settings.custom_upstreams_enabled = false;
        assert!(bootstrap_hosts(&settings).is_empty());
    }

    #[test]
    fn rebuild_requests_coalesce_into_one_pass() {
        let queue = RebuildQueue {
            pending: Mutex::new(Rebuild::default()),
            wake: Condvar::new(),
        };
        assert_eq!(queue.take(Duration::from_millis(1)), None);
        queue.request(Rebuild::POLICIES);
        queue.request(Rebuild::IP_SETS);
        queue.request(Rebuild::POLICIES);
        let work = queue.take(Duration::ZERO).unwrap();
        assert!(work.has(Rebuild::POLICIES) && work.has(Rebuild::IP_SETS));
        assert!(!work.has(Rebuild::PHISHING));
        assert_eq!(queue.take(Duration::from_millis(1)), None);
    }

    #[test]
    fn feed_shrink_warns_only_on_a_sharp_drop_from_a_meaningful_size() {
        // A big feed losing more than half is a warning.
        assert!(feed_shrank(50_000, 10_000));
        assert!(feed_shrank(100, 49));
        // Losing exactly half or less is ordinary churn, no warning.
        assert!(!feed_shrank(100, 50));
        assert!(!feed_shrank(50_000, 49_000));
        // Tiny feeds never warn, however steep the relative drop.
        assert!(!feed_shrank(99, 1));
        assert!(!feed_shrank(10, 0));
        // Growth is never a shrink.
        assert!(!feed_shrank(1_000, 2_000));
    }

    #[test]
    fn admin_only_saves_skip_the_engine_rebuild_but_policy_changes_do_not() {
        let base = Settings::default();

        // Saving only the backup target (or its run-status) touches nothing the DNS
        // engine reads, so it must not trigger a rebuild.
        let mut only_backup = base.clone();
        only_backup.backup_sync.enabled = true;
        only_backup.backup_sync.host = "192.168.20.161".to_owned();
        only_backup.backup_sync.last_run_ms = 1_795_000_000_000;
        assert!(only_non_engine_fields_changed(&base, &only_backup));

        // The alert webhook and the metrics token are engine-irrelevant too.
        let mut only_webhook = base.clone();
        only_webhook.notifications.webhook_url = "https://example.test/hook".to_owned();
        assert!(only_non_engine_fields_changed(&base, &only_webhook));
        let mut only_token = base.clone();
        only_token.metrics_token = "a-token".to_owned();
        assert!(only_non_engine_fields_changed(&base, &only_token));

        // Toggling a feature module (or changing chaff intensity) drives the module
        // supervisor, not the DNS engine, so it must not trigger a rebuild.
        let mut only_module = base.clone();
        only_module.modules.privacy.enabled = true;
        only_module.modules.privacy.chaff_intensity = 40;
        assert!(only_non_engine_fields_changed(&base, &only_module));

        // Forwarding rules swap their own table; no feed rebuild.
        let mut only_forwarding = base.clone();
        only_forwarding.modules.conditional_forwarding.enabled = true;
        only_forwarding
            .forwarding
            .rules
            .push(justdns_config::ForwardRule::default());
        assert!(only_non_engine_fields_changed(&base, &only_forwarding));

        // An identical save is a no-op and need not rebuild either.
        assert!(only_non_engine_fields_changed(&base, &base.clone()));

        // A real DNS-policy change still forces the full rebuild.
        let mut policy = base.clone();
        policy.blocked_services.push("tiktok".to_owned());
        assert!(!only_non_engine_fields_changed(&base, &policy));

        // And a policy change bundled with a backup change is not skippable.
        let mut both = only_backup.clone();
        both.safe_search = !base.safe_search;
        assert!(!only_non_engine_fields_changed(&base, &both));
    }

    #[test]
    fn upstream_host_names_collects_dot_and_doh() {
        use justdns_dns::upstream::*;
        let config = UpstreamConfig {
            mode: UpstreamMode::Racing,
            upstreams: vec![
                Upstream::plain(IpAddr::from([8, 8, 8, 8])),
                Upstream::dot(IpAddr::from([9, 9, 9, 9]), "dns.quad9.net"),
                Upstream::doh(IpAddr::from([1, 1, 1, 1]), "one.one"),
                Upstream::dot(IpAddr::from([9, 9, 9, 10]), "dns.quad9.net"),
            ],
            rules: vec![DomainRule {
                suffix: "example.".parse().unwrap(),
                upstream: Upstream::doh(IpAddr::from([45, 90, 28, 0]), "dns.nextdns.io"),
            }],
            recursive: None,
        };
        let names = upstream_host_names(&config);
        assert_eq!(names, &["dns.nextdns.io", "dns.quad9.net", "one.one"]);
    }
}
