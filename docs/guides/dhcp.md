# JustDHCP

JustDHCP is a built-in DHCPv4 server. It automatically assigns IPv4 addresses, gateway and DNS servers to devices on the network.

## Enabling

The module is enabled under **Settings > Modules > JustDHCP**. Once enabled the **JustDHCP** page appears in the navigation.

## Address Pool

The pool defines the range of automatically assigned addresses:

- **Pool Start / Pool End** — e.g. `192.168.1.100` to `192.168.1.250`
- **Subnet Mask** — e.g. `255.255.255.0`
- **Gateway** — default gateway for clients (usually the router)
- **DNS Servers** — defaults to the server's own IP; can be overridden manually
- **Domain** — optional local domain name (e.g. `lan`)
- **Lease Duration** — how long an address stays reserved (default: 24 hours)

## Static Assignments

Under "Static Assignments" a fixed IP can be bound to a MAC address. The device then always receives the same address regardless of the pool.

## Lease Table

Shows all active leases: MAC address, IP, hostname, expiry time and whether the assignment is static. Dynamic leases can be deleted manually.

## Network Interface

When the server has multiple NICs the interface must be specified (e.g. `eth0`). With a single NIC the field can be left empty.

## Docker

DHCP requires `network_mode: host` (default since v0.59.1-rc2). Bridge mode does not work for DHCP because broadcast packets do not reach the container.

## Cluster (HA)

In a cluster the DHCP server runs exclusively on the primary node. Leases are stored locally and replicated to followers when needed. On failover the new primary takes over with the last saved leases.

## Notes

- Only one DHCP server should be active on the network. Disable any existing router DHCP before enabling JustDHCP.
- Changes to pool or gateway take effect on the next lease renewal.
- Leases are persisted to disk periodically (every 5 minutes) and on shutdown.
