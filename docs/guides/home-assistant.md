# Home Assistant

*A German version of this guide is in [home-assistant.de.md](home-assistant.de.md).*

The **JustDNS integration for Home Assistant** shows your JustDNS figures in Home
Assistant and lets you control it from dashboards and automations: queries and blocks of
the last 24 hours, protection on or off, pause, cache, block lists, updates and the state
of every cluster node. It talks only to your JustDNS node, with an
[API token](users-roles-mfa.md#api-tokens) you can revoke at any time. No cloud.

The integration lives in its own repository:
[bonderaustriaAT/justdns-homeassistant](https://github.com/bonderaustriaAT/justdns-homeassistant).
Its README has the full list of entities, services and options.

## Requirements

| | Minimum |
|---|---|
| JustDNS | v0.56.0-rc18 or later (beta channel), or v0.56.0 or later (stable channel) |
| Home Assistant | 2025.3 |
| HACS | 2.0 (called **Marketplace** in newer versions) |

Older JustDNS versions have no API tokens; setup then fails with "The API token is wrong
or was revoked." Update first under **System & diagnostics**, card **Update**
([Updating JustDNS](updates.md)).

## 1. Create an API token

In JustDNS open **Account > API tokens**. In a cluster, do this on the main node; the
token works on every node after the next sync.

1. Name it, for example *Home Assistant*.
2. Pick the role. It decides what Home Assistant can do:

   | Role | In Home Assistant |
   |---|---|
   | Viewer | All figures and states, read only |
   | Editor | plus *Clear DNS cache*, *Update block lists* and the service `allow_domain` |
   | Administrator | plus the *Protection* switch, pause buttons, the services `pause` and `resume`, the update entity and one sensor per other cluster node |

3. Confirm with your password (and your two-factor code, if on).
4. **Create token** and copy it right away. It starts with `jdns_` and is shown once.

Pick the lowest role that covers what you want. A token never does more than your own
account.

## 2. Install the integration

1. In Home Assistant open **HACS** (newer versions: **Marketplace**), the three dots top
   right, **Custom repositories**.
2. Repository `https://github.com/bonderaustriaAT/justdns-homeassistant`, type
   **Integration**, **Add**.
3. Search for **JustDNS**, **Download**, then restart Home Assistant.

## 3. Add JustDNS

**Settings > Devices & services > Add integration > JustDNS**, then enter the address
of the JustDNS dashboard (for example `http://192.168.1.10:8080`) and the token.

With several nodes, add each node as its own entry with the same token. Changes (pause,
cache, lists, allow) go to the main node automatically, because the other nodes only
accept reads. If Home Assistant cannot reach the main node at the address from the
cluster settings, set **Main node address** in the integration's options.

## Good to know

- **Figures** are those of the whole cluster for the last 24 hours, the same as on the
  JustDNS overview, whichever node you added.
- **Updates:** the update entity's **Install** updates JustDNS with the usual safety
  backup. In a cluster it starts the cluster update on the main node, so all nodes update
  one after another, the main node last. Needs an Administrator token and JustDNS
  v0.56.0-rc20 or later.
- **Who may press what:** the services are for Home Assistant administrators only.
  Switches and buttons can be pressed by every Home Assistant user who sees them on a
  dashboard, so keep them off dashboards children or guests use.
- **Audit log:** changes from Home Assistant appear in the JustDNS
  [audit log](users-roles-mfa.md#the-audit-log-administrators) under the token's
  account.
- **Revoke** the token under **Account > API tokens** to cut Home Assistant off at once;
  Home Assistant then asks for a new token.
- **Notifications:** JustDNS webhooks carry an `event` field (for example `node_down`,
  `update`), handy for a Home Assistant webhook trigger
  ([Notifications & alerts](notifications.md)).
