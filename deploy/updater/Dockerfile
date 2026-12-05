# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The JustDNS updater sidecar: a Docker CLI, curl and jq, and nothing else. It
# watches a request file on the shared data volume and performs the pull and the
# container swap that the dashboard asks for, through the Docker API. It has the
# Docker socket; the DNS process never does.
# 29.3+: client API floor 1.40 (29.0-29.2 refused hosts below Docker 25).
FROM docker:29.10-cli

# jq fuer Requests und die Container-Spec, curl fuer die Docker API.
RUN apk add --no-cache jq curl

COPY clone-spec.jq /usr/local/lib/justdns-updater/clone-spec.jq
COPY prune.awk /usr/local/lib/justdns-updater/prune.awk
COPY entrypoint.sh /usr/local/bin/justdns-updater
RUN chmod +x /usr/local/bin/justdns-updater

# Eigene Version (Release-Tag), gegen Rueckschritte beim Selbstupdate.
ARG APP_VERSION=dev
ENV JUSTDNS_UPDATER_VERSION=$APP_VERSION
# Als Datei: eine fest gespeicherte Container-Variable kann veralten.
RUN echo "$APP_VERSION" > /usr/local/lib/justdns-updater/version

# Dieser Sidecar kann einen aelteren per JUSTDNS_UPDATER_TAKEOVER abloesen.
LABEL at.justdns.updater.takeover="1"

ENTRYPOINT ["/usr/local/bin/justdns-updater"]
