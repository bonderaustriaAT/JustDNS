// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Quellunabhaengiges Zwischenformat der Uebernahme.
//!
//! Jede Quelle fuellt dasselbe [`Import`]: Abos, Blockzeilen, Allowzeilen und
//! Geraete, dazu [`Skipped`] fuer jeden nicht uebernehmbaren Posten und
//! [`Note`] fuer die Bereiche die nur gezaehlt werden.

use serde::{Deserialize, Serialize};

/// Art der Quelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    PiHole5,
    PiHole6,
    AdGuardHome,
}

impl SourceKind {
    /// Anzeigename der Quelle.
    pub fn label(self) -> &'static str {
        match self {
            Self::PiHole5 => "Pi-hole v5",
            Self::PiHole6 => "Pi-hole v6",
            Self::AdGuardHome => "AdGuard Home",
        }
    }
}

/// Quelle samt erkannter Version. Haelt nie Zugangsdaten.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub kind: SourceKind,
    /// Version wie von der Quelle gemeldet, falls sie eine meldet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Woher gelesen wurde: Host ohne Zugangsdaten oder der Dateiname.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// Wirkung eines Abos.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ListKind {
    Block,
    Allow,
}

/// Ein Blocklisten-Abo der Quelle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subscription {
    pub url: String,
    pub name: String,
    pub kind: ListKind,
    pub enabled: bool,
}

/// Eine Block- oder Allowzeile als normalisierter Domainname. `enabled` traegt
/// den Schalter der Quelle: ein dort abgeschalteter Eintrag wird abgeschaltet
/// uebernommen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub domain: String,
    pub enabled: bool,
}

impl Rule {
    /// Eingeschalteter Eintrag.
    pub fn on(domain: impl Into<String>) -> Self {
        Self {
            domain: domain.into(),
            enabled: true,
        }
    }
}

/// Ein benanntes Geraet: `target` ist eine normalisierte IP oder ein CIDR.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub target: String,
    pub name: String,
}

/// Bereich eines nicht uebernommenen Postens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkippedItem {
    Subscription,
    BlockRule,
    AllowRule,
    Device,
    Rewrite,
    LocalRecord,
    Group,
}

/// Grund, warum ein Posten nicht uebernommen wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkipReason {
    /// Freie Regex, JustDNS filtert ohne Regex-Engine.
    Regex,
    /// Option schraenkt den Geltungsbereich ein (`$dnstype=`, `$client=`).
    RestrictiveOption,
    /// Die Quelle liefert keinen Namen.
    NoName,
    /// Geraet nur ueber MAC-Adresse bekannt.
    MacAddress,
    /// AdGuard-ClientID statt Adresse.
    ClientId,
    /// Quelle fuehrt mehrere Adressen fuer ein Geraet.
    ManyAddresses,
    /// Nur zur Laufzeit erkanntes Geraet, in der Quelle nicht angelegt.
    RuntimeClient,
    /// Zieladresse weder IP noch CIDR.
    UnknownTarget,
    /// Abo-URL weder `http` noch `https`, oder mit Zugangsdaten.
    UnsupportedUrl,
    /// Abo-URL zeigt ins eigene Netz oder auf den Knoten selbst.
    InternalAddress,
    /// Zeile ergibt keinen gueltigen Domainnamen.
    Invalid,
    /// Obergrenze des Bereichs erreicht.
    LimitReached,
    /// Zielbereich wird bewusst nicht uebernommen.
    OutOfScope,
    /// Kosmetikregel von AdGuard (`##`, `#%#`, `#@#`): blendet Teile einer
    /// Seite aus, hat mit Namensaufloesung nichts zu tun.
    CosmeticRule,
}

impl SkipReason {
    /// Kurztext fuer Bericht und Oberflaeche.
    pub fn text(self) -> &'static str {
        match self {
            Self::Regex => "Regex wird nicht uebernommen, JustDNS filtert ohne Regex",
            Self::RestrictiveOption => "Option schraenkt die Regel ein",
            Self::NoName => "Quelle liefert keinen Namen",
            Self::MacAddress => "MAC-Adresse laesst sich nicht abbilden",
            Self::ClientId => "ClientID laesst sich nicht abbilden",
            Self::ManyAddresses => {
                "Quelle fuehrt mehrere Adressen fuer dieses Geraet, ein Geraet in JustDNS hat genau eine; bitte von Hand je Adresse anlegen"
            }
            Self::RuntimeClient => "nur zur Laufzeit erkannt, in der Quelle nicht angelegt",
            Self::UnknownTarget => "Zieladresse ist weder IP noch CIDR",
            Self::UnsupportedUrl => "nur http und https ohne Zugangsdaten",
            Self::InternalAddress => {
                "Adresse zeigt auf den Knoten selbst oder ins eigene Netz, Abo wird nicht angelegt"
            }
            Self::Invalid => "ergibt keinen gueltigen Domainnamen",
            Self::LimitReached => "Obergrenze des Bereichs erreicht",
            Self::OutOfScope => "Bereich wird nicht uebernommen",
            Self::CosmeticRule => {
                "Kosmetikregel wirkt im Browser, nicht im DNS, und laesst sich nicht abbilden"
            }
        }
    }
}

/// Ein Posten der nicht uebernommen wird, mit Rohwert und Grund.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub item: SkippedItem,
    /// Rohwert der Quelle, gekuerzt und von Steuerzeichen befreit.
    pub raw: String,
    pub reason: SkipReason,
    /// Zusatz, etwa der Name zu einer nicht abbildbaren Adresse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Bereich, der nur gezaehlt und benannt wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Topic {
    // DHCP, Statistik und Protokoll werden nirgends gelesen und darum auch nie
    // gemeldet, sie haben hier keinen Posten.
    Groups,
    Rewrites,
    LocalRecords,
    Upstreams,
    DnsOptions,
    Accounts,
}

/// Ein nur gezaehlter Bereich, mit den Namen zum Nachtragen von Hand.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    pub topic: Topic,
    pub count: usize,
    /// Benennung der Posten, gekuerzt auf [`crate::limits::MAX_NOTE_ITEMS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<String>,
}

/// Alles, was eine Quelle hergibt, quellunabhaengig.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Import {
    pub source: SourceInfo,
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    /// Blockzeilen als normalisierte Domainnamen.
    #[serde(default)]
    pub block: Vec<Rule>,
    /// Allowzeilen als normalisierte Domainnamen.
    #[serde(default)]
    pub allow: Vec<Rule>,
    #[serde(default)]
    pub devices: Vec<Device>,
    #[serde(default)]
    pub skipped: Vec<Skipped>,
    #[serde(default)]
    pub notes: Vec<Note>,
    /// Posten, die ueber [`crate::limits::MAX_SKIPPED`] hinaus anfielen und
    /// darum nicht einzeln aufgefuehrt sind. Die Zahl bleibt im Bericht, damit
    /// nichts spurlos verschwindet.
    #[serde(default)]
    pub skipped_over_limit: usize,
}

impl Import {
    /// Leeres Zwischenformat fuer `source`.
    pub fn new(source: SourceInfo) -> Self {
        Self {
            source,
            subscriptions: Vec::new(),
            block: Vec::new(),
            allow: Vec::new(),
            devices: Vec::new(),
            skipped: Vec::new(),
            notes: Vec::new(),
            skipped_over_limit: 0,
        }
    }

    /// Posten als nicht uebernehmbar vermerken.
    pub fn skip(&mut self, item: SkippedItem, raw: &str, reason: SkipReason) {
        self.skipped.push(Skipped {
            item,
            raw: crate::validate::safe_text(raw, crate::limits::MAX_RAW),
            reason,
            detail: None,
        });
    }

    /// Wie [`Import::skip`], mit Zusatz.
    pub fn skip_with(&mut self, item: SkippedItem, raw: &str, reason: SkipReason, detail: &str) {
        self.skip(item, raw, reason);
        if let Some(last) = self.skipped.last_mut() {
            last.detail = Some(crate::validate::safe_text(detail, crate::limits::MAX_NAME));
        }
    }

    /// Nur gezaehlten Bereich vermerken; nichts eintragen wenn `count` null ist.
    pub fn note(&mut self, topic: Topic, count: usize, items: Vec<String>) {
        if count == 0 {
            return;
        }
        let items = items
            .iter()
            .take(crate::limits::MAX_NOTE_ITEMS)
            .map(|item| crate::validate::safe_text(item, crate::limits::MAX_NAME))
            .collect();
        self.notes.push(Note {
            topic,
            count,
            items,
        });
    }

    /// Zahl der Posten je Grund, fuer die Vorschau.
    pub fn skipped_count(&self, reason: SkipReason) -> usize {
        self.skipped
            .iter()
            .filter(|entry| entry.reason == reason)
            .count()
    }

    /// Zahl der abgeschaltet uebernommenen Zeilen eines Bereichs.
    pub fn disabled_rules(rules: &[Rule]) -> usize {
        rules.iter().filter(|rule| !rule.enabled).count()
    }

    /// Doppelte Domains und Abos entfernen, Reihenfolge der Quelle bleibt.
    pub fn dedup(&mut self) {
        dedup_rules(&mut self.block);
        dedup_rules(&mut self.allow);
        let mut seen = std::collections::HashSet::new();
        self.subscriptions
            .retain(|entry| seen.insert(entry.url.clone()));
        let mut seen = std::collections::HashSet::new();
        self.devices
            .retain(|entry| seen.insert(entry.target.clone()));
    }
}

/// Doppelte Domains entfernen. Kommt eine Domain ein- und abgeschaltet vor,
/// gewinnt eingeschaltet.
fn dedup_rules(rules: &mut Vec<Rule>) {
    let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut kept: Vec<Rule> = Vec::new();
    for rule in rules.drain(..) {
        match at.get(&rule.domain) {
            Some(index) => kept[*index].enabled |= rule.enabled,
            None => {
                at.insert(rule.domain.clone(), kept.len());
                kept.push(rule);
            }
        }
    }
    *rules = kept;
}
