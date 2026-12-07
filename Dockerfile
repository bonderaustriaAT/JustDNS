# syntax=docker/dockerfile:1
# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later

# Build the web UI so its bundle can be embedded into the binary. The bundle is
# architecture-neutral, so this stage always runs on the build host's platform,
# never under emulation, even when the image targets another architecture.
FROM --platform=$BUILDPLATFORM node:24-slim AS ui
WORKDIR /ui
# The release version (git tag) is baked into the bundle so the UI can show it.
# Defaults to "dev" for a plain `docker build`; the image workflow passes the tag.
ARG APP_VERSION=dev
ENV APP_VERSION=$APP_VERSION
COPY crates/justdns-web/ui/package.json crates/justdns-web/ui/package-lock.json ./
RUN npm ci
COPY crates/justdns-web/ui/ ./
RUN npm run build

# Build the release binary against the workspace, with the UI bundle in place
# so rust-embed can embed it. cargo-chef splits dependency compilation — the slow
# part, including DuckDB's bundled C++ sources — into its own layer that stays
# cached until Cargo.toml/Cargo.lock change. A source change then recompiles only
# the workspace crates. sccache additionally caches the compiled .rlib/.rmeta of
# every crate (dependencies AND workspace crates) through the GitHub Actions
# cache backend, so even a code change reuses every unchanged crate from the
# previous build: a release that touches three of fourteen workspace crates
# rebuilds exactly those three, the rest come from the cache.
# Stays on Debian 12: libnfs-sys binds libnfs 5 (libnfs.so.13); Debian 13 ships
# libnfs 6 with a changed API.
FROM rust:1-slim-bookworm AS chef
# g++ builds DuckDB's bundled C++ during the dependency cook below; mold is a much
# faster linker, which shortens the final link of the large DuckDB-backed binary —
# the slow tail of every warm build, where the deps are already cached.
# g++/mold as above; clang + libnfs-dev let the optional `nfs` feature compile
# (libnfs-sys runs bindgen against libnfs's headers and links libnfs). The
# matching libnfs.so is copied into the runtime stage below.
RUN apt-get update && apt-get install -y g++ mold clang libnfs-dev && rm -rf /var/lib/apt/lists/*
RUN cargo install cargo-chef@0.1.78 sccache@0.20.1 --locked
# Link with mold instead of GNU ld. Set after cargo-chef is installed (so its own,
# already-built binary is unaffected); the planner and build stages inherit it.
ENV RUSTFLAGS="-Clink-arg=-fuse-ld=mold"
# Route every compilation through sccache with the GitHub Actions cache backend,
# so compiled artifacts survive between image builds. The GHA backend is off by
# default: a local build uses the local sccache directory only. Cache endpoint
# and runtime token come per RUN as BuildKit secrets, never as ARG/ENV: the
# token changes every workflow run and invalidated every layer from here on,
# the dependency cook included.
ARG SCCACHE_GHA_ENABLED=false
# CC/CXX über sccache: C/C++ der Build-Skripte (DuckDB, ~20 min kalt) mitgecacht.
ENV RUSTC_WRAPPER=sccache \
    CC="sccache gcc" \
    CXX="sccache g++" \
    SCCACHE_DIR=/sccache \
    SCCACHE_GHA_ENABLED=${SCCACHE_GHA_ENABLED} \
    ACTIONS_CACHE_SERVICE_V2=true
WORKDIR /src

# Distil the workspace down to a dependency recipe (just the manifests).
FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
# Compile only the dependencies from the recipe. This layer is reused as long as
# the dependency set is unchanged, so it does not rebuild on an ordinary code or
# release-version change. sccache additionally puts every compiled .rlib into
# the GHA cache, so the workspace build below finds unchanged dependency crates
# already compiled and skips them.
COPY --from=planner /src/recipe.json recipe.json
# Secret mounts: endpoint + token as env, not part of the cache key.
RUN --mount=type=secret,id=ACTIONS_CACHE_URL,env=ACTIONS_CACHE_URL \
    --mount=type=secret,id=ACTIONS_RESULTS_URL,env=ACTIONS_RESULTS_URL \
    --mount=type=secret,id=ACTIONS_RUNTIME_TOKEN,env=ACTIONS_RUNTIME_TOKEN \
    cargo chef cook --release --recipe-path recipe.json
# Now the real sources and the prebuilt UI bundle; from here only our own crates
# recompile. (APP_VERSION is a runtime env set in the runtime stage, not needed
# to compile, so it is deliberately absent here and does not invalidate caches.)
# sccache finds every crate whose source hash matches a previous build in the
# GHA cache and reuses the .rlib — a release touching three crates rebuilds
# those three, the other eleven come from the cache.
COPY . .
COPY --from=ui /ui/dist crates/justdns-web/ui/dist
# `--features nfs` compiles the in-process NFS backup transport (libnfs); the
# SMB transport shells out to smbclient and needs no build feature. amd64 only:
# the libnfs crate does not compile on arm64 (c_char is unsigned there), so the
# arm64 build leaves NFS out and reports it as unavailable; SMB works on both.
ARG TARGETARCH
RUN --mount=type=secret,id=ACTIONS_CACHE_URL,env=ACTIONS_CACHE_URL \
    --mount=type=secret,id=ACTIONS_RESULTS_URL,env=ACTIONS_RESULTS_URL \
    --mount=type=secret,id=ACTIONS_RUNTIME_TOKEN,env=ACTIONS_RUNTIME_TOKEN \
    features=""; [ "$TARGETARCH" = "arm64" ] || features="--features nfs"; \
    cargo build --release --locked $features --bin justdns \
    && cp target/release/justdns /usr/local/bin/justdns
# Stage libnfs for the runtime. Its directory depends on the architecture
# (x86_64-linux-gnu, aarch64-linux-gnu), gcc names the right one.
RUN mkdir -p /out/lib \
    && cp -a "/usr/lib/$(gcc -print-multiarch)"/libnfs.so.13* /out/lib/

# Fetch the offline GeoIP databases (DB-IP Lite, CC BY 4.0) so the dashboard can
# show the country and network each answer resolves into out of the box, with no
# runtime network lookups. The free DB-IP files are published monthly with the
# month in the path, so we try the current month and fall back to the previous
# one. A failed download is NOT fatal: the binary degrades gracefully with no
# database (the feature simply stays off), so a db-ip.com outage never blocks
# building the image. An operator can override these at runtime with their own
# MaxMind GeoLite2 files via JUSTDNS_GEOIP_COUNTRY_DB / JUSTDNS_GEOIP_ASN_DB; see
# docs/guides/geoip.md for attribution and the bring-your-own setup.
# Plain downloads, architecture-neutral: runs on the build host's platform.
FROM --platform=$BUILDPLATFORM debian:13.8-slim AS geoip
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl ca-certificates \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /geoip
# Pin the fallback to the first of this month minus one day, so it lands in the
# previous month on every date — `date -d 'last month'` would roll forward to the
# current month on the 29th-31st and defeat the fallback.
RUN set -eu; \
    base="https://download.db-ip.com/free"; \
    prev="$(date -u -d "$(date -u +%Y-%m-01) -1 day" +%Y-%m)"; \
    for kind in country asn; do \
      ok=0; \
      for month in "$(date -u +%Y-%m)" "$prev"; do \
        if curl -fsSL "$base/dbip-$kind-lite-$month.mmdb.gz" -o "dbip-$kind-lite.mmdb.gz"; then \
          ok=1; break; \
        fi; \
      done; \
      if [ "$ok" = 1 ]; then \
        gunzip "dbip-$kind-lite.mmdb.gz"; \
      else \
        echo "WARNING: could not download dbip-$kind-lite; GeoIP enrichment stays off until a database is provided" >&2; \
        rm -f "dbip-$kind-lite.mmdb.gz"; \
      fi; \
    done

# Runtime: just the binary. TLS roots are compiled in (webpki-roots), so no
# system certificate store is needed for DoT/DoH upstreams. curl is added only
# so the container HEALTHCHECK below can probe the web endpoint.
FROM debian:13.8-slim AS runtime
# curl for the container healthcheck; smbclient for the scheduled off-box backup,
# which uploads to a Samba/SMB share via the smbclient CLI (no mount needed).
RUN apt-get update \
    && apt-get install -y --no-install-recommends curl smbclient \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /usr/local/bin/justdns /usr/local/bin/justdns
# The NFS transport links libnfs.so.13 dynamically. The build stage is Debian 12
# (libnfs.so.13), the runtime is Debian 13 (which ships libnfs.so.14, a different
# SONAME), so we carry the exact shared object the binary was linked against from
# the build stage rather than apt-installing a mismatched one. libnfs13 depends
# only on libc6, which is forward-compatible, so it loads cleanly here.
# /usr/local/lib is on the default linker path for every architecture.
COPY --from=build /out/lib/ /usr/local/lib/
RUN ldconfig
# The bundled offline GeoIP databases; the binary's defaults point here. Copied
# as a directory so a download that failed above (leaving one or both files out)
# still builds — the binary just finds no database and leaves the feature off.
COPY --from=geoip /geoip/ /usr/share/justdns/geoip/

# The release version (git tag) so the backend can report it at /api/diag. The
# build arg is the same one the UI stage bakes into the bundle; re-declaring it
# here hands it to the runtime process too. Defaults to "dev" for a plain build.
ARG APP_VERSION=dev
ENV APP_VERSION=$APP_VERSION
# Version zusaetzlich als Datei: NAS-Oberflaechen speichern Image-Variablen fest
# im Container, die Datei kommt mit jedem Image neu.
RUN echo "$APP_VERSION" > /usr/share/justdns/version

ENV JUSTDNS_LISTEN=0.0.0.0:53 \
    JUSTDNS_WEB_LISTEN=0.0.0.0:8080 \
    JUSTDNS_IPV6=false \
    JUSTDNS_DATA_DIR=/data \
    JUSTDNS_DB_PATH=/data/queries.duckdb \
    JUSTDNS_CONFIG_PATH=/data/config.json \
    JUSTDNS_AUTH_PATH=/data/auth.json \
    JUSTDNS_LISTS_PATH=/data/lists.json \
    JUSTDNS_LISTS_CACHE=/data/lists-cache \
    JUSTDNS_REWRITES_PATH=/data/rewrites.json \
    JUSTDNS_ACCESS_PATH=/data/access-requests.json \
    JUSTDNS_CLIENTS_PATH=/data/clients.json \
    JUSTDNS_SCHEDULES_PATH=/data/schedules.json \
    JUSTDNS_AUDIT_PATH=/data/audit.log \
    JUSTDNS_REPORTS_PATH=/data/reports.json \
    JUSTDNS_DOT_LISTEN=0.0.0.0:853 \
    JUSTDNS_DOH_LISTEN=0.0.0.0:8443 \
    JUSTDNS_TLS_DIR=/data/tls \
    JUSTDNS_CERTS_DIR=/data/certs \
    JUSTDNS_SYSLOG_DIR=/data/logs \
    JUSTDNS_SECRET_KEY_PATH=/keys/master.key \
    JUSTDNS_GEOIP_COUNTRY_DB=/usr/share/justdns/geoip/dbip-country-lite.mmdb \
    JUSTDNS_GEOIP_ASN_DB=/usr/share/justdns/geoip/dbip-asn-lite.mmdb

# The query log and secret files persist here; mount a volume to keep them
# across restarts.
VOLUME /data

# The at-rest encryption key lives in its own volume, kept apart from /data so a
# copied data volume cannot also decrypt the secret files. Generated on first
# boot if absent. Back it up separately — losing it makes the sealed files
# unreadable.
VOLUME /keys

HEALTHCHECK --interval=30s --timeout=3s --start-period=10s --retries=3 \
    CMD port="${JUSTDNS_WEB_LISTEN##*:}"; curl -fs "http://localhost:${port:-8080}/api/health" || exit 1

EXPOSE 53/udp 53/tcp 80/tcp 443/tcp 8080/tcp 853/tcp 8443/tcp 9443/tcp
ENTRYPOINT ["/usr/local/bin/justdns"]
