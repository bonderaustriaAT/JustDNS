// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Root docker-compose.yml must match deploy/docker-compose.yml (updater sidecar included).

use std::path::Path;

fn body(path: &Path) -> String {
    let text = std::fs::read_to_string(path).expect("compose file readable");
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn root_compose_matches_deploy_bundle() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let top = body(&root.join("docker-compose.yml"));
    let deploy = body(&root.join("deploy/docker-compose.yml"));
    assert_eq!(
        top, deploy,
        "docker-compose.yml drifted from deploy/docker-compose.yml"
    );
    assert!(top.contains("justdns-updater"), "updater sidecar missing");
}
