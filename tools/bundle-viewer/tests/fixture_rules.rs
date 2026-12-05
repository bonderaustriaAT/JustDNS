// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

use justdns_bundle_viewer::bundle::Bundle;
use justdns_bundle_viewer::fixture;
use justdns_bundle_viewer::report;
use justdns_bundle_viewer::rules::{self, Finding, Severity};

fn load() -> (Bundle, Vec<Finding>) {
    let b = Bundle::from_zip_bytes("sample.zip", &fixture::zip_bytes()).expect("fixture lesbar");
    let f = rules::run_all(&b);
    (b, f)
}

fn find<'a>(f: &'a [Finding], rule: &str) -> Vec<&'a Finding> {
    f.iter().filter(|x| x.rule == rule).collect()
}

#[test]
fn bundle_parts_parsed() {
    let (b, _) = load();
    assert_eq!(b.node_name(), "dns-keller");
    assert_eq!(b.version().as_deref(), Some("0.56.0-rc11"));
    assert!(b.summary.is_some());
    assert_eq!(b.startup_reports.len(), 2);
    assert!(b.startup_reports[0].0.contains("123000"), "neuester zuerst");
    assert_eq!(b.events("blockpage").len(), 2);
    assert!(b.log.len() >= 7);
    assert_eq!(b.audit.len(), 2);
    // kaputte Teile landen als Hinweis, nicht als Absturz
    assert!(b.problems.iter().any(|p| p.contains("state/devices.json")));
    assert!(b.problems.iter().any(|p| p.contains("journal/lists.jsonl")));
}

#[test]
fn port_80_in_use() {
    let (_, f) = load();
    let p = find(&f, "port-bind");
    assert_eq!(p.len(), 1, "{p:#?}");
    assert!(p[0].title.contains("0.0.0.0:80"));
    assert!(p[0].title.contains("Block-Seite HTTP"));
    assert!(p[0].explanation.contains("NAS"));
    assert_eq!(p[0].severity, Severity::Warnung);
    assert!(!p[0].evidence.is_empty());
}

#[test]
fn ha_join_404() {
    let (_, f) = load();
    let h = find(&f, "ha-join-404");
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].severity, Severity::Kritisch);
    assert!(h[0].explanation.contains("macvlan"));
    // lastError aus state/ha.json
    let s = find(&f, "ha-sync");
    assert_eq!(s.len(), 1);
    assert!(s[0].title.contains("192.168.20.10:8080"));
}

#[test]
fn unclean_stop_with_oom() {
    let (_, f) = load();
    let u = find(&f, "unclean-stop");
    assert_eq!(u.len(), 1);
    assert_eq!(u[0].severity, Severity::Kritisch);
    assert!(u[0].explanation.contains("OOM"));
}

#[test]
fn justhome_rules() {
    let (_, f) = load();
    let h = find(&f, "home-check");
    assert_eq!(h.len(), 1);
    assert!(h[0].title.contains("2 Einträge"), "{}", h[0].title);
    assert!(h[0].title.contains("proxmox.lan:8006"));
    assert!(!h[0].title.contains("router.lan"));
    assert_eq!(find(&f, "home-no-blockpage").len(), 1);
}

#[test]
fn log_and_startup_diff() {
    let (_, f) = load();
    let l = find(&f, "log-summary");
    assert_eq!(l.len(), 1);
    assert!(l[0].title.contains("2 Fehler"), "{}", l[0].title);
    assert!(l[0].title.contains("3 Warnungen"), "{}", l[0].title);
    let d = find(&f, "startup-diff");
    assert_eq!(d.len(), 1);
    assert!(
        d[0].evidence
            .iter()
            .any(|e| e.starts_with("Netzwerkmodus: macvlan -> bridge"))
    );
    assert!(d[0].evidence.iter().any(|e| e.starts_with("Version:")));
}

#[test]
fn no_false_positives() {
    let (_, f) = load();
    for r in [
        "upstream-health",
        "panic",
        "exit-error",
        "feed-fail",
        "feed-shrank",
        "tls",
        "backup",
        "updater-phase",
        "updater-start",
        "updater-heartbeat",
        "updater-check",
        "liveness-loops",
        "ha-removed",
        "ha-detached",
        "geoip",
    ] {
        assert!(find(&f, r).is_empty(), "unerwartet: {r}");
    }
    assert_eq!(find(&f, "liveness-failing").len(), 1);
}

#[test]
fn sorted_by_severity_and_report() {
    let (b, f) = load();
    assert!(f.windows(2).all(|w| w[0].severity <= w[1].severity));
    let r = report::full_report(&b, &f);
    assert!(r.contains("dns-keller"));
    assert!(r.contains("Cluster-Beitritt scheitert mit 404"));
    assert!(r.contains("ERROR"));
    assert!(!r.contains('\u{2013}') && !r.contains('\u{2014}'));
}

#[test]
fn key_grouping_and_windows_bind_text() {
    use justdns_bundle_viewer::fixture::{files, zip_from};
    let mut fs = files();
    let extra = [
        r#"{"atMs":1,"area":"blockpage","action":"blockpage-http","outcome":"fail","key":"blockpage-http","detail":"Normalerweise darf jede Socketadresse nur jeweils einmal verwendet werden. (os error 10048) (address 127.0.0.1:18081)"}"#,
        r#"{"atMs":2,"area":"lists","action":"feed","outcome":"fail","key":"oisd-big","detail":"oisd-big: HTTP 503"}"#,
        r#"{"atMs":3,"area":"lists","action":"feed-shrank","outcome":"warn","key":"oisd-big","detail":"oisd-big: 90000 -> 1200 entries"}"#,
        r#"{"atMs":4,"area":"ha","action":"sync","outcome":"fail","key":"sync:n-peer2","detail":"timeout"}"#,
        r#"{"atMs":5,"area":"upstream","action":"health","outcome":"fail","key":"cloudflare","detail":"timeout"}"#,
        r#"{"atMs":6,"area":"home","action":"refresh","outcome":"ok","detail":"JustHome inactive: module off"}"#,
    ];
    let mut body = String::new();
    for l in extra {
        body.push_str(l);
        body.push('\n');
    }
    fs.push(("journal/extra.jsonl".into(), body));
    let b = Bundle::from_zip_bytes("x.zip", &zip_from(&fs)).unwrap();
    let f = rules::run_all(&b);
    let p = find(&f, "port-bind");
    assert!(
        p.iter()
            .any(|x| x.title.contains("127.0.0.1:18081") && x.title.contains("Block-Seite HTTP")),
        "{p:#?}"
    );
    assert!(find(&f, "feed-fail")[0].title.contains("oisd-big"));
    assert!(find(&f, "feed-shrank")[0].title.contains("oisd-big"));
    assert!(
        find(&f, "ha-sync")
            .iter()
            .any(|x| x.title.contains("n-peer2"))
    );
    assert!(find(&f, "upstream-health")[0].title.contains("cloudflare"));
}

#[test]
fn empty_zip_does_not_crash() {
    use std::io::{Cursor, Write};
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    w.start_file("foo.txt", zip::write::SimpleFileOptions::default())
        .unwrap();
    w.write_all(b"x").unwrap();
    let bytes = w.finish().unwrap().into_inner();
    let b = Bundle::from_zip_bytes("leer.zip", &bytes).unwrap();
    let f = rules::run_all(&b);
    assert!(f.is_empty());
    let r = report::full_report(&b, &f);
    assert!(r.contains("nicht im Paket"));
    assert!(report::system_rows(&b)[0].1.contains("nicht im Paket"));
}

fn bundle_from(journal: &[&str], log: &str) -> Vec<Finding> {
    let mut body = String::new();
    for l in journal {
        body.push_str(l);
        body.push('\n');
    }
    let files = vec![
        ("journal/mixed.jsonl".to_string(), body),
        ("logs/system.log".to_string(), log.to_string()),
    ];
    let b =
        Bundle::from_zip_bytes("t.zip", &justdns_bundle_viewer::fixture::zip_from(&files)).unwrap();
    rules::run_all(&b)
}

#[test]
fn newest_event_wins() {
    let f = bundle_from(
        &[
            r#"{"atMs":10,"area":"dns","action":"listen","key":"dns","outcome":"fail","detail":"dns udp on 0.0.0.0:53: Address in use (os error 98)"}"#,
            r#"{"atMs":20,"area":"dns","action":"listen","key":"dns","outcome":"ok","detail":"dns udp+tcp listening on 0.0.0.0:53"}"#,
            r#"{"atMs":10,"area":"ha","action":"removed-by-peer","key":"membership","outcome":"warn","detail":"removed"}"#,
            r#"{"atMs":20,"area":"ha","action":"removed-by-peer","key":"membership","outcome":"ok","detail":"detached node opened its peer API again"}"#,
            r#"{"atMs":10,"area":"upstream","action":"health","key":"quad9","outcome":"fail","detail":"timeout"}"#,
            r#"{"atMs":20,"area":"upstream","action":"health","key":"quad9","outcome":"ok","detail":"ok"}"#,
            r#"{"atMs":10,"area":"ha","action":"querylog-pull","key":"querylog:n2","outcome":"fail","detail":"timeout"}"#,
            r#"{"atMs":20,"area":"ha","action":"querylog-pull","key":"querylog:n2","outcome":"ok","detail":"recovered"}"#,
            r#"{"atMs":10,"area":"tls","action":"cert-store","outcome":"fail","detail":"bad pem"}"#,
            r#"{"atMs":20,"area":"tls","action":"cert-store","outcome":"ok","detail":"stored"}"#,
            r#"{"atMs":10,"area":"lists","action":"feed","key":"oisd","outcome":"fail","detail":"oisd: HTTP 503"}"#,
            r#"{"atMs":20,"area":"lists","action":"feed","key":"oisd","outcome":"ok","detail":"oisd: 41000 entries"}"#,
        ],
        "",
    );
    assert!(f.is_empty(), "{f:#?}");
}

#[test]
fn open_problems_and_new_names() {
    let f = bundle_from(
        &[
            r#"{"atMs":10,"area":"dns","action":"listen","key":"dns","outcome":"fail","detail":"dns udp on 0.0.0.0:53: Address in use (os error 98)"}"#,
            r#"{"atMs":11,"area":"dns","action":"listen-down","outcome":"fail","detail":"dns tcp on 0.0.0.0:5353: Permission denied (os error 13)"}"#,
            r#"{"atMs":10,"area":"lists","action":"feed","key":"hagezi","outcome":"warn","detail":"hagezi: 90000 -> 1200 entries, shrank sharply"}"#,
            r#"{"atMs":10,"area":"ha","action":"removed-by-peer","key":"membership","outcome":"warn","detail":"removed by n1"}"#,
            r#"{"atMs":10,"area":"ha","action":"querylog-pull","key":"querylog:n2","outcome":"fail","detail":"timeout"}"#,
            r#"{"atMs":10,"area":"upstream","action":"health","key":"quad9","outcome":"fail","detail":"timeout"}"#,
        ],
        "2026-12-05T09:21:27.378434Z  WARN justdns_geoip: geoip database unavailable; skipping which=\"asn\"",
    );
    let dns = find(&f, "port-bind");
    assert_eq!(dns.len(), 2, "{dns:#?}");
    assert!(
        dns.iter()
            .all(|x| x.severity == Severity::Kritisch && x.title.starts_with("DNS-Listener"))
    );
    assert!(find(&f, "feed-shrank")[0].title.contains("hagezi"));
    assert!(find(&f, "feed-fail").is_empty());
    assert_eq!(find(&f, "ha-removed").len(), 1);
    assert!(find(&f, "ha-sync").iter().any(|x| x.title.contains("n2")));
    let u = find(&f, "upstream-health");
    assert_eq!(u[0].severity, Severity::Kritisch);
    assert!(u[0].title.contains("quad9"));
    let g = find(&f, "geoip");
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].severity, Severity::Hinweis);
    assert!(find(&f, "updater-heartbeat").is_empty());
}
