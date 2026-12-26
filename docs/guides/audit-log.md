# Audit log

The audit log records security-relevant events: sign-ins, account changes, settings and administrative actions. Only administrators can see it.

## Recorded events

- Sign-ins (local + OIDC, successful + failed, with IP and user agent)
- Account management (create, delete, password, MFA, roles)
- Settings changes (with changed fields listed)
- DNS cache clear, GeoIP database reload
- Protection pause/resume (with duration)
- Lists, rewrites, aliases, clients, groups, schedules
- Backups, certificates, updates
- HA actions (connect, disconnect, primary change)
- JustPort, JustConnect

## New fields

Every entry now includes:

- **IP address** of the caller (for sign-ins, from X-Forwarded-For or socket)
- **User agent** of the browser (for sign-ins)
- **Node ID** of the node that recorded the event (for HA clusters)

## Filtering and search

The audit page offers filters by:

- User (actor)
- Action (prefix search, e.g. `login` finds all login events)
- Outcome (success/failure)

Pagination with 50 entries per page and CSV export are also available.

## Details view

Click an entry to expand its details: IP address, user agent, node and detail information.

## HA cluster

In a cluster the primary node collects audit entries from all nodes. Each entry carries the node ID so you can see where the event happened. Followers keep a local copy; the primary merges on every sync cycle.

## CSV export

The "CSV export" button downloads the full log as CSV (all fields including IP, user agent, node).

## Retention

The audit log stores up to 2000 entries. Older entries are evicted by priority: read actions first, then configuration changes, security events last.
