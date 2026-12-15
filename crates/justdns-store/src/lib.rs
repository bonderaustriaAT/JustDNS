// SPDX-FileCopyrightText: 2026 JustDNS contributors
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Persistence for the query log: the durable DuckDB store and the in-memory
//! hot view that feeds the dashboard.

mod duck;
mod event;
mod recorder;
mod store;

pub use duck::{
    AddressCountRow, ClientOrigin, ClientTally, Cursor, DuckReader, DuckStore, HistoryRow,
    OriginEdge, OriginScope, OriginSummary, PeriodReport, PhishingFilter, QueryFilter, SlotCount,
    StoreError, TrackerScanRow, WindowSummary, WindowTotals, natural_key,
};
pub use event::{
    DnssecStatus, PhishingFlag, PhishingKind, QueryEvent, QuerySource, QueryTrace, QueryTransport,
    ReasonCategory, TraceOutcome, TraceStage, TraceStep,
};
pub use recorder::{
    ActivityBucket, ClientActivity, ClientCount, DayStats, DomainCount, Recorder, ResolverStat,
    Stats,
};
pub use store::Store;
