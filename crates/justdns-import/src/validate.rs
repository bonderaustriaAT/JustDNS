// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pruefung der Fremddaten aus der Quelle. Nichts wird uebernommen wie
//! geliefert: Abo-URLs, Namen, Domainzeilen und Geraeteadressen gehen hier
//! durch, bevor sie ins Zwischenformat kommen.

use std::net::IpAddr;

use crate::limits;
use crate::model::SkipReason;

/// Text ohne Steuer- und Formatzeichen, auf `max` Zeichen gekuerzt. Auch
/// unsichtbare Formatzeichen fallen weg: mit ihnen laesst sich ein Name optisch
/// faelschen, etwa eine Leserichtung umdrehen.
pub fn safe_text(raw: &str, max: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max));
    for ch in raw.chars() {
        if out.chars().count() >= max {
            break;
        }
        if ch.is_control() {
            out.push(' ');
        } else if is_format_char(ch) {
            continue;
        } else {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

/// Unsichtbare Formatzeichen (Unicode Cf) samt der Leerzeichen, die wie
/// Formatzeichen wirken.
fn is_format_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0x00AD
            | 0x061C
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// Name aus der Quelle, oder `None` wenn die Quelle keinen liefert.
pub fn name(raw: Option<&str>) -> Option<String> {
    let text = safe_text(raw?, limits::MAX_NAME);
    (!text.is_empty()).then_some(text)
}

/// Abo-URL pruefen: nur `http` und `https`, keine Zugangsdaten im Authority-Teil,
/// Laenge begrenzt, und nicht auf den Knoten selbst oder ins eigene Netz. Die
/// URL stammt aus einer Fremddatei, darum derselbe Guard wie fuer jeden anderen
/// ausgehenden Weg; ein Hostname wird dafuer aufgeloest.
pub fn subscription_url(raw: &str) -> Result<String, SkipReason> {
    let url = raw.trim();
    if url.is_empty() || url.len() > limits::MAX_URL {
        return Err(SkipReason::UnsupportedUrl);
    }
    if url.chars().any(char::is_control) || url.contains(char::is_whitespace) {
        return Err(SkipReason::UnsupportedUrl);
    }
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .ok_or(SkipReason::UnsupportedUrl)?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // `user:pass@host` wuerde Zugangsdaten mitschleppen.
    if authority.is_empty() || authority.contains('@') {
        return Err(SkipReason::UnsupportedUrl);
    }
    if justdns_netguard::host_is_ssrf_target(url) {
        return Err(SkipReason::InternalAddress);
    }
    Ok(url.to_owned())
}

/// Geraeteadresse normalisieren: einzelne IP oder CIDR. Alles andere ergibt den
/// passenden Grund fuer die Liste der nicht uebernommenen Posten.
pub fn device_target(raw: &str) -> Result<String, SkipReason> {
    let value = raw.trim();
    if value.is_empty() || value.len() > limits::MAX_TARGET {
        return Err(SkipReason::UnknownTarget);
    }
    if is_mac(value) {
        return Err(SkipReason::MacAddress);
    }
    if let Some((address, prefix)) = value.split_once('/') {
        let address: IpAddr = address.parse().map_err(|_| SkipReason::ClientId)?;
        let mut bits: u8 = prefix.parse().map_err(|_| SkipReason::UnknownTarget)?;
        let width = if address.is_ipv4() { 32 } else { 128 };
        if bits > width {
            return Err(SkipReason::UnknownTarget);
        }
        // Ein abgebildetes Netz wird erst ab den letzten 32 Bit zu einem
        // IPv4-Netz, darueber bleibt es ein IPv6-Netz.
        let address = match unmap(address) {
            IpAddr::V4(v4) if bits >= 96 => {
                bits -= 96;
                IpAddr::V4(v4)
            }
            _ => address,
        };
        let width = if address.is_ipv4() { 32 } else { 128 };
        // Ein Praefix ueber die ganze Breite ist dieselbe einzelne Adresse,
        // sonst stuende dasselbe Geraet zweimal in der Liste.
        if bits == width {
            return Ok(mask(address, bits).to_string());
        }
        return Ok(format!("{}/{bits}", mask(address, bits)));
    }
    match value.parse::<IpAddr>() {
        Ok(address) => Ok(unmap(address).to_string()),
        // Buchstaben ohne Trenner sind bei AdGuard eine ClientID.
        Err(_) => Err(SkipReason::ClientId),
    }
}

/// IPv4-abgebildetes IPv6 (`::ffff:1.2.3.4`) auf die IPv4-Form zurueckfuehren:
/// Anfragen kommen mit der IPv4-Adresse an, beide Formen waeren sonst zwei
/// Geraete.
fn unmap(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        other => other,
    }
}

/// Netzanteil einer Adresse, damit `192.168.30.17/24` als `192.168.30.0/24` steht.
fn mask(address: IpAddr, bits: u8) -> IpAddr {
    match address {
        IpAddr::V4(v4) => {
            let raw = u32::from(v4);
            let kept = if bits == 0 {
                0
            } else {
                raw & (u32::MAX << (32 - u32::from(bits)))
            };
            IpAddr::V4(kept.into())
        }
        IpAddr::V6(v6) => {
            let raw = u128::from(v6);
            let kept = if bits == 0 {
                0
            } else {
                raw & (u128::MAX << (128 - u32::from(bits)))
            };
            IpAddr::V6(kept.into())
        }
    }
}

/// Sechs Hex-Paare mit `:` oder `-`.
fn is_mac(value: &str) -> bool {
    let parts: Vec<&str> = value.split([':', '-']).collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Pi-hole schreibt eine Wildcard als Regex `(\.|^)domain\.tld$`. Genau diese
/// Form ergibt wieder einen Domainnamen, jede andere Regex nicht.
pub fn wildcard_from_regex(pattern: &str) -> Option<String> {
    let pattern = pattern.trim();
    let body = pattern
        .strip_prefix(r"(\.|^)")
        .or_else(|| pattern.strip_prefix(r"(^|\.)"))?;
    let body = body.strip_suffix('$')?;
    if body.is_empty() {
        return None;
    }
    // Nur escapte Punkte und gewoehnliche Namenszeichen, sonst bleibt es Regex.
    let mut domain = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some('.') => domain.push('.'),
                _ => return None,
            },
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '_' => domain.push(ch),
            _ => return None,
        }
    }
    justdns_filter::parse_rule(&domain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_only_http_and_https_without_credentials() {
        assert_eq!(
            subscription_url(" https://example.com/liste.txt ").as_deref(),
            Ok("https://example.com/liste.txt")
        );
        for bad in [
            "file:///etc/passwd",
            "ftp://example.com/x",
            "https://user:pass@example.com/x",
            "https:// example.com",
            "",
            "example.com/liste.txt",
        ] {
            assert_eq!(
                subscription_url(bad),
                Err(SkipReason::UnsupportedUrl),
                "{bad}"
            );
        }
    }

    #[test]
    fn urls_into_the_own_network_are_refused() {
        for bad in [
            "http://127.0.0.1/liste.txt",
            "http://localhost:8080/liste.txt",
            "http://192.168.20.1/liste.txt",
            "http://10.0.0.5/x",
            "http://[::1]/x",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            assert_eq!(
                subscription_url(bad),
                Err(SkipReason::InternalAddress),
                "{bad}"
            );
        }
    }

    #[test]
    fn targets_normalise_or_name_their_reason() {
        assert_eq!(
            device_target("192.168.20.184").as_deref(),
            Ok("192.168.20.184")
        );
        assert_eq!(
            device_target("192.168.30.17/24").as_deref(),
            Ok("192.168.30.0/24")
        );
        assert_eq!(device_target("2001:db8::1").as_deref(), Ok("2001:db8::1"));
        // IPv4-abgebildetes IPv6 ergibt dieselbe Adresse wie die IPv4-Form.
        assert_eq!(
            device_target("::ffff:192.168.20.184").as_deref(),
            Ok("192.168.20.184")
        );
        assert_eq!(
            device_target("::ffff:192.168.20.184/128").as_deref(),
            Ok("192.168.20.184")
        );
        // Volle Praefixbreite ist dieselbe einzelne Adresse.
        assert_eq!(device_target("1.2.3.4/32").as_deref(), Ok("1.2.3.4"));
        assert_eq!(device_target("2001:db8::1/128").as_deref(), Ok("2001:db8::1"));
        assert_eq!(
            device_target("aa:bb:cc:dd:ee:01"),
            Err(SkipReason::MacAddress)
        );
        assert_eq!(
            device_target("AA-BB-CC-DD-EE-01"),
            Err(SkipReason::MacAddress)
        );
        assert_eq!(device_target("handy-kind1"), Err(SkipReason::ClientId));
        assert_eq!(
            device_target("192.168.1.0/33"),
            Err(SkipReason::UnknownTarget)
        );
        assert_eq!(device_target(""), Err(SkipReason::UnknownTarget));
    }

    #[test]
    fn only_the_pihole_wildcard_form_becomes_a_domain() {
        assert_eq!(
            wildcard_from_regex(r"(\.|^)beispiel\.de$").as_deref(),
            Some("beispiel.de")
        );
        assert_eq!(
            wildcard_from_regex(r"(^|\.)spielzeug-shop\.at$").as_deref(),
            Some("spielzeug-shop.at")
        );
        for free in [
            r"^ads?[0-9]*\.",
            r"telemetrie.*\.(de|com)$",
            r".*\.doubleclick\..*",
            r"^(pixel|beacon)\.[a-z]+\.(net|io)$",
            r"analytics?[-_.].*\.cloud$",
            r"(\.|^)$",
        ] {
            assert_eq!(wildcard_from_regex(free), None, "{free}");
        }
    }

    #[test]
    fn text_loses_control_characters_and_is_cut() {
        assert_eq!(safe_text("a\nb\tc", 32), "a b c");
        assert_eq!(safe_text("abcdef", 3), "abc");
        // Unsichtbare Formatzeichen fallen weg, der Name bleibt lesbar.
        assert_eq!(safe_text("Bue\u{202e}orech\u{200b}ner", 32), "Bueorechner");
        assert_eq!(safe_text("\u{feff}Gast", 32), "Gast");
        assert_eq!(name(Some("  ")), None);
        assert_eq!(name(None), None);
    }
}
