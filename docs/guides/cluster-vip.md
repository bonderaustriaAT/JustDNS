# Virtual DNS address (Cluster VIP)

*Eine deutsche Fassung dieser Anleitung liegt in [cluster-vip.de.md](cluster-vip.de.md).*

In a cluster you can configure a **shared virtual IP address** that always reaches the
healthiest node. The elected node binds the address via `ip addr add` and sends
Gratuitous ARP packets so the network picks up the change immediately. If the holding
node goes down, the next-best node takes over automatically.

## Prerequisites

| Requirement | Why |
|---|---|
| Linux container or host | `ip addr add/del` and raw AF_PACKET (GARP) are Linux-only. |
| `CAP_NET_ADMIN` | Required to bind the address. Docker: `--cap-add=NET_ADMIN`. LXC: available by default. |
| Host networking (Docker) | In bridge mode GARP does not reach the physical network. |
| Free IPv4 address in the same subnet | The VIP must not belong to another device. |

## Setup

1. Open **High Availability → Virtual DNS address**.
2. Enter the desired **IPv4 address** (e.g. `192.168.1.200`).
3. Optional: specify the **network interface**. Empty = automatic (default route).
4. **Save**.
5. On every node that should participate in the election: enable **Participates in VIP election** and set the **priority** (0–255, lower = preferred).

The VIP serves DNS ports only (53, 853, 8443). The web UI is not reachable through it.

## Election

The election is **deterministic**, with no voting protocol:

- All nodes with VIP participation enabled are sorted by priority (ascending), then node ID (ascending).
- The first healthy node in the list wins.
- The new holder waits 5 seconds (claim delay) before binding the address.

### Quorum

- **2 VIP nodes:** No quorum needed — the healthiest wins directly.
- **3+ VIP nodes:** Quorum (>50% reachable) required. If quorum is lost, the holder releases the address to prevent split-brain.

## State machine

| State | Meaning |
|---|---|
| Disabled | No VIP configured or node does not participate. |
| Standby | VIP active, node waiting for election win. |
| Claiming | Node won the election, waiting 5 s before binding. |
| Holding | Node has bound the VIP and is sending GARP. |
| Releasing | Node is giving up the address (e.g. quorum lost). |
| Unavailable | CAP_NET_ADMIN missing or interface unusable. |

## Warnings

- **CAP_NET_ADMIN missing**: Start the container with `--cap-add=NET_ADMIN`.
- **Docker bridge detected**: VIP only works with `--network=host`.

## API

| Method | Path | Description |
|---|---|---|
| GET | `/api/ha/vip` | VIP status, holder, eligible nodes |
| PUT | `/api/ha/vip` | Set or clear VIP address + interface |
| PUT | `/api/ha/vip/node` | Set own participation + priority |
