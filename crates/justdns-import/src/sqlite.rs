// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Lesender Zugriff auf eine SQLite-Datei, nur so weit wie `gravity.db` es
//! braucht: Tabellen aus `sqlite_master` finden und ihre Zeilen durchlaufen.
//! Keine Abfragesprache, kein Schreiben, keine Fremdbibliothek.

use std::collections::HashMap;

use crate::ImportError;

/// Ein Wert einer Zeile.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl Value {
    /// Text, oder `None` bei jedem anderen Typ.
    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// Ganzzahl, auch aus einem Text der eine ist.
    pub(crate) fn int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            Self::Text(text) => text.parse().ok(),
            _ => None,
        }
    }
}

/// Geoeffnete Datei samt Seitengroesse und Tabellenverzeichnis.
pub(crate) struct Database {
    bytes: Vec<u8>,
    page_size: usize,
    usable: usize,
    /// Tabellenname auf Wurzelseite und Spaltennamen.
    tables: HashMap<String, (u32, Vec<String>)>,
}

impl Database {
    /// Datei pruefen und `sqlite_master` einlesen.
    pub(crate) fn open(bytes: Vec<u8>) -> Result<Self, ImportError> {
        if bytes.len() < 100 || !bytes.starts_with(b"SQLite format 3\0") {
            return Err(ImportError::BadFile("keine SQLite-Datei".into()));
        }
        let raw = u16::from_be_bytes([bytes[16], bytes[17]]);
        let page_size = if raw == 1 { 65_536 } else { usize::from(raw) };
        if page_size < 512 || !page_size.is_power_of_two() || bytes.len() < page_size {
            return Err(ImportError::BadFile("Seitengroesse unbrauchbar".into()));
        }
        let usable = page_size - usize::from(bytes[20]);
        if usable < 480 {
            return Err(ImportError::BadFile("Seitengroesse unbrauchbar".into()));
        }
        let mut db = Self {
            bytes,
            page_size,
            usable,
            tables: HashMap::new(),
        };
        db.read_master()?;
        Ok(db)
    }

    /// Spaltennamen einer Tabelle.
    pub(crate) fn columns(&self, table: &str) -> Option<&[String]> {
        self.tables.get(table).map(|(_, columns)| &columns[..])
    }

    /// Zeilen einer Tabelle als Wertelisten in Spaltenreihenfolge. Fehlende
    /// Spalten am Zeilenende werden mit `Null` aufgefuellt.
    pub(crate) fn rows(&self, table: &str) -> Result<Vec<Vec<Value>>, ImportError> {
        let Some((root, columns)) = self.tables.get(table) else {
            return Err(ImportError::BadFile(format!("Tabelle {table} fehlt")));
        };
        let mut rows = Vec::new();
        let mut seen = 0usize;
        self.walk(*root, &mut seen, &mut |payload| {
            let mut values = decode_record(payload)?;
            values.resize(columns.len(), Value::Null);
            rows.push(values);
            Ok(())
        })?;
        Ok(rows)
    }

    /// `sqlite_master` durchlaufen und jede Tabelle merken.
    fn read_master(&mut self) -> Result<(), ImportError> {
        let mut found = Vec::new();
        let mut seen = 0usize;
        self.walk(1, &mut seen, &mut |payload| {
            let values = decode_record(payload)?;
            // sqlite_master: type, name, tbl_name, rootpage, sql
            if values.len() < 5 || values[0].text() != Some("table") {
                return Ok(());
            }
            let (Some(name), Some(root)) = (values[1].text(), values[3].int()) else {
                return Ok(());
            };
            let Ok(root) = u32::try_from(root) else {
                return Ok(());
            };
            let columns = values[4].text().map(column_names).unwrap_or_default();
            if root > 0 && !columns.is_empty() {
                found.push((name.to_owned(), root, columns));
            }
            Ok(())
        })?;
        for (name, root, columns) in found {
            self.tables.insert(name, (root, columns));
        }
        Ok(())
    }

    fn page(&self, number: u32) -> Result<&[u8], ImportError> {
        let number = number as usize;
        if number == 0 {
            return Err(ImportError::BadFile("Seite 0".into()));
        }
        let start = (number - 1) * self.page_size;
        let end = start + self.page_size;
        self.bytes
            .get(start..end)
            .ok_or_else(|| ImportError::BadFile("Seite fehlt".into()))
    }

    /// Jede Nutzlast eines Tabellen-B-Baums besuchen. `seen` zaehlt Seiten und
    /// bricht einen Zyklus ab.
    fn walk(
        &self,
        number: u32,
        seen: &mut usize,
        emit: &mut impl FnMut(&[u8]) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        *seen += 1;
        if *seen > self.bytes.len() / self.page_size + 1 {
            return Err(ImportError::BadFile("B-Baum laeuft im Kreis".into()));
        }
        let page = self.page(number)?;
        // Seite 1 traegt den 100-Byte-Dateikopf vor dem Seitenkopf.
        let offset = if number == 1 { 100 } else { 0 };
        let head = page
            .get(offset..)
            .ok_or_else(|| ImportError::BadFile("Seitenkopf fehlt".into()))?;
        if head.len() < 12 {
            return Err(ImportError::BadFile("Seitenkopf zu kurz".into()));
        }
        let kind = head[0];
        let cells = usize::from(u16::from_be_bytes([head[3], head[4]]));
        let header_len = match kind {
            0x0d => 8,
            0x05 => 12,
            _ => return Err(ImportError::BadFile("kein Tabellen-B-Baum".into())),
        };
        let pointers = head
            .get(header_len..header_len + cells * 2)
            .ok_or_else(|| ImportError::BadFile("Zellenverzeichnis zu kurz".into()))?;
        for pointer in pointers.chunks_exact(2) {
            let at = usize::from(u16::from_be_bytes([pointer[0], pointer[1]]));
            let cell = page
                .get(at..)
                .ok_or_else(|| ImportError::BadFile("Zelle ausserhalb der Seite".into()))?;
            match kind {
                0x0d => {
                    let (size, rest) = varint(cell)?;
                    let (_rowid, rest) = varint(rest)?;
                    let payload = self.payload(rest, size)?;
                    emit(&payload)?;
                }
                _ => {
                    let child = u32::from_be_bytes(
                        cell.get(..4)
                            .ok_or_else(|| ImportError::BadFile("Kindzeiger fehlt".into()))?
                            .try_into()
                            .expect("4 Byte"),
                    );
                    self.walk(child, seen, emit)?;
                }
            }
        }
        if kind == 0x05 {
            let right = u32::from_be_bytes(head[8..12].try_into().expect("4 Byte"));
            if right != 0 {
                self.walk(right, seen, emit)?;
            }
        }
        Ok(())
    }

    /// Nutzlast einer Zelle, bei Bedarf aus der Kette der Ueberlaufseiten.
    fn payload(&self, cell: &[u8], size: u64) -> Result<Vec<u8>, ImportError> {
        let size =
            usize::try_from(size).map_err(|_| ImportError::BadFile("Nutzlast zu gross".into()))?;
        let max_local = self.usable - 35;
        if size <= max_local {
            return cell
                .get(..size)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| ImportError::BadFile("Nutzlast zu kurz".into()));
        }
        let min_local = ((self.usable - 12) * 32 / 255) - 23;
        let k = min_local + (size - min_local) % (self.usable - 4);
        let local = if k <= max_local { k } else { min_local };
        let mut out = cell
            .get(..local)
            .ok_or_else(|| ImportError::BadFile("Nutzlast zu kurz".into()))?
            .to_vec();
        let mut next = u32::from_be_bytes(
            cell.get(local..local + 4)
                .ok_or_else(|| ImportError::BadFile("Ueberlaufzeiger fehlt".into()))?
                .try_into()
                .expect("4 Byte"),
        );
        while out.len() < size {
            if next == 0 {
                return Err(ImportError::BadFile("Ueberlaufkette bricht ab".into()));
            }
            let page = self.page(next)?;
            next = u32::from_be_bytes(page[..4].try_into().expect("4 Byte"));
            let take = (size - out.len()).min(self.usable - 4);
            out.extend_from_slice(
                page.get(4..4 + take)
                    .ok_or_else(|| ImportError::BadFile("Ueberlaufseite zu kurz".into()))?,
            );
        }
        Ok(out)
    }
}

/// Spaltennamen aus dem `CREATE TABLE`-Text. Reicht fuer die schlichten
/// Definitionen in `gravity.db`.
fn column_names(sql: &str) -> Vec<String> {
    let Some(open) = sql.find('(') else {
        return Vec::new();
    };
    let Some(close) = sql.rfind(')') else {
        return Vec::new();
    };
    let body = &sql[open + 1..close];
    let mut columns = Vec::new();
    let mut depth = 0usize;
    let mut part = String::new();
    for ch in body.chars() {
        match ch {
            '(' => {
                depth += 1;
                part.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                part.push(ch);
            }
            ',' if depth == 0 => {
                push_column(&mut columns, &part);
                part.clear();
            }
            _ => part.push(ch),
        }
    }
    push_column(&mut columns, &part);
    columns
}

fn push_column(columns: &mut Vec<String>, part: &str) {
    let part = part.trim();
    let Some(first) = part.split_whitespace().next() else {
        return;
    };
    let name = first.trim_matches(['"', '`', '[', ']', '\'']);
    // Tabellenbedingungen stehen wie Spalten in der Liste.
    const CONSTRAINTS: [&str; 6] = ["primary", "unique", "check", "foreign", "constraint", "key"];
    if name.is_empty() || CONSTRAINTS.contains(&name.to_ascii_lowercase().as_str()) {
        return;
    }
    columns.push(name.to_owned());
}

/// Eine Zeile aus ihrer Nutzlast.
fn decode_record(payload: &[u8]) -> Result<Vec<Value>, ImportError> {
    let (header_len, _) = varint(payload)?;
    let header_len = usize::try_from(header_len)
        .map_err(|_| ImportError::BadFile("Satzkopf zu gross".into()))?;
    if header_len > payload.len() {
        return Err(ImportError::BadFile("Satzkopf zu lang".into()));
    }
    let mut head = &payload[varint_len(payload)?..header_len];
    let mut body = &payload[header_len..];
    let mut values = Vec::new();
    while !head.is_empty() {
        let (serial, rest) = varint(head)?;
        head = rest;
        let (value, used) = read_value(serial, body)?;
        body = &body[used..];
        values.push(value);
    }
    Ok(values)
}

fn read_value(serial: u64, body: &[u8]) -> Result<(Value, usize), ImportError> {
    let short = |len: usize| -> Result<&[u8], ImportError> {
        body.get(..len)
            .ok_or_else(|| ImportError::BadFile("Wert zu kurz".into()))
    };
    Ok(match serial {
        0 => (Value::Null, 0),
        1..=6 => {
            let len = match serial {
                1..=4 => serial as usize,
                5 => 6,
                _ => 8,
            };
            let raw = short(len)?;
            let mut value = if raw[0] & 0x80 != 0 { -1i64 } else { 0 };
            for byte in raw {
                value = (value << 8) | i64::from(*byte);
            }
            (Value::Int(value), len)
        }
        7 => (
            Value::Real(f64::from_be_bytes(short(8)?.try_into().expect("8 Byte"))),
            8,
        ),
        8 => (Value::Int(0), 0),
        9 => (Value::Int(1), 0),
        10 | 11 => (Value::Null, 0),
        _ => {
            let len = ((serial - 12) / 2) as usize;
            let raw = short(len)?;
            if serial % 2 == 0 {
                (Value::Blob(raw.to_vec()), len)
            } else {
                (Value::Text(String::from_utf8_lossy(raw).into_owned()), len)
            }
        }
    })
}

/// Variable Ganzzahl nach SQLite, hoechstens neun Bytes.
fn varint(bytes: &[u8]) -> Result<(u64, &[u8]), ImportError> {
    let mut value = 0u64;
    for index in 0..9 {
        let byte = *bytes
            .get(index)
            .ok_or_else(|| ImportError::BadFile("Zahl bricht ab".into()))?;
        if index == 8 {
            value = (value << 8) | u64::from(byte);
            return Ok((value, &bytes[9..]));
        }
        value = (value << 7) | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok((value, &bytes[index + 1..]));
        }
    }
    Err(ImportError::BadFile("Zahl bricht ab".into()))
}

fn varint_len(bytes: &[u8]) -> Result<usize, ImportError> {
    let (_, rest) = varint(bytes)?;
    Ok(bytes.len() - rest.len())
}
