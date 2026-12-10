// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The support bundle reads the data format marker by name, from a crate that
//! cannot depend on this binary. This keeps the two spellings together.

use std::path::Path;

/// Beide Seiten müssen denselben Namen nennen. Der Test liest beide Quellen, sonst
/// würde eine Umbenennung auf der Schreibseite unbemerkt durchgehen.
#[test]
fn support_bundle_reads_the_marker_this_binary_writes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let writer = std::fs::read_to_string(root.join("src/upgrade.rs")).expect("upgrade source");
    let reader = std::fs::read_to_string(root.join("../justdns-web/src/support/bundle.rs"))
        .expect("bundle source");
    let name = "\".justdns-format\"";
    assert!(
        writer.contains(&format!("FORMAT_FILE: &str = {name}")),
        "justdns::upgrade::FORMAT_FILE no longer is {name}; the support bundle reads that name"
    );
    assert!(
        reader.contains(name),
        "the support bundle no longer reads {name}; keep it in step with \
         justdns::upgrade::FORMAT_FILE"
    );
}
