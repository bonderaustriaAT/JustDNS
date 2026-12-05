// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Beispiel-Paket schreiben: `cargo run --example make_fixture -- <ziel.zip>`

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "justdns-support-sample.zip".into());
    let bytes = justdns_bundle_viewer::fixture::zip_bytes();
    match std::fs::write(&out, &bytes) {
        Ok(()) => println!("{out} geschrieben ({} Bytes)", bytes.len()),
        Err(e) => {
            eprintln!("{out}: {e}");
            std::process::exit(1);
        }
    }
}
