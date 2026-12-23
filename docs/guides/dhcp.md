# JustDHCP

*A German version of this guide is available at [dhcp.de.md](dhcp.de.md).*

JustDHCP is the built-in DHCPv4 server of JustDNS. It automatically assigns IPv4 addresses, gateway, DNS servers and other options to devices on the network. With the multi-pool expansion you can create multiple pools with their own ranges, options and lease durations, for example one pool for the office and one for guests.

## Enabling

Enable the module under **Modules > Overview** on the **JustDHCP** card. The **JustDHCP** page then appears in the navigation with the tabs **Pools**, **Leases**, **Static** and **Events**.

Important: only one DHCP server should be active on the network. Disable any existing router DHCP before enabling JustDHCP.

## Interface

Under **Settings** select the network interface JustDHCP listens on (e.g. `eth0`). With a single NIC JustDHCP detects the interface automatically.

The field lists the machine's interfaces. The selection takes effect when the module starts: JustDHCP then answers on that interface only. Without a selection it answers on all of them. With several networks, set the interface so that nothing is answered on the guest network or towards the internet. The change takes effect after the module restarts.

If the configured interface does not exist or the permissions are missing, DHCP keeps running and answers on all interfaces. The reason is written to the log.

### Host networking is required

In Docker the container must run with `network_mode: host` (default since v0.59.1-rc2). In bridge mode broadcast packets do not reach the container, so DHCP will not work.

JustDNS checks this itself. If it detects bridge mode, the module cannot be switched on at all, the toggle stays disabled and the page gives the reason. It also does not listen at startup when a configuration brought along from elsewhere has the module enabled. The **Health** page then shows a hint.

Allowed are: native installation in an LXC, a container with `network_mode: host`, and macvlan or ipvlan. Only the Docker bridge is blocked, because DHCP cannot work there.

### In a cluster

Only the primary node hands out addresses. The other nodes listen but do not answer, otherwise a device would get conflicting replies. Leases are synced across the cluster, so a new primary does not hand out addresses twice. A node that is not handing out addresses shows a hint on the JustDHCP page.

## Pools

A pool defines an address range and the options clients receive along with their IP. You can create multiple pools, for example:

| Pool | Range | Use |
|---|---|---|
| Office | `192.168.10.100` to `192.168.10.200` | Workstations |
| Guests | `192.168.20.100` to `192.168.20.150` | Guest network |
| IoT | `192.168.30.50` to `192.168.30.100` | Smart home devices |

### Creating a pool

Under **Pools > Add pool** you specify:

- **Name**: a descriptive name like `Office` or `Guest-WiFi`
- **Pool Start / Pool End**: the address range, e.g. `192.168.10.100` to `192.168.10.200`
- **Subnet Mask**: e.g. `255.255.255.0` (`/24`)

Without further configuration the pool inherits the global options. Everything else can be customized per pool.

### Pool options

Each pool has its own options that clients receive during address assignment:

| Option | Example | Description |
|---|---|---|
| **Gateway** | `192.168.10.1` | Default gateway for clients (usually the router) |
| **DNS Servers** | `192.168.10.5` | Defaults to the JustDNS IP; can be overridden |
| **Domain** | `office.lan` | Local domain name for clients |
| **NTP Server** | `192.168.10.1` | Time server for clients |
| **Lease Duration** | `86400` | How long an address stays reserved, in seconds (default: 24 hours) |

Shorter lease durations (e.g. 3600 for one hour) are good for guest pools where devices come and go. Longer durations (86400 or more) for fixed workstations.

### Exclude ranges

Within a pool you can exclude ranges. JustDHCP will not assign addresses from these ranges even if they fall within the pool range. Typical use: a switch or printer has a static IP in the middle of the pool range.

Under **Edit pool > Excludes** enter start and end IP. Multiple ranges per pool are supported:

```
Pool:     192.168.10.100 - 192.168.10.200
Exclude:  192.168.10.120 - 192.168.10.125   (printers, switches)
Exclude:  192.168.10.180 - 192.168.10.185   (management devices)
```

## Static leases

A static assignment binds a MAC address to a fixed IP. The device receives the same address on every request regardless of the pool. Static leases are ideal for servers, NAS devices, printers and other devices that should always be reachable at the same IP.

Under **Static > Add assignment**:

- **MAC Address**: e.g. `AA:BB:CC:11:22:33`
- **IP Address**: the desired fixed IP
- **Hostname**: optional, for easier identification
- **Pool**: optional, associates the assignment with a specific pool. The IP does not need to be within the pool range.

Static leases take priority over dynamic ones. When a device with a known MAC address sends a request it receives the assigned IP even if the pool would assign a different one.

### Converting a lease to static

In the lease table any active dynamic lease can be converted to a static assignment via the context menu. MAC and IP are carried over, the hostname as well if present.

## Lease management

The **Leases** tab shows all active assignments:

| Column | Content |
|---|---|
| **IP** | The assigned address |
| **MAC** | The client's MAC address |
| **Hostname** | Name reported by the client |
| **Pool** | Which pool the lease belongs to |
| **Expiry** | When the lease expires |
| **Type** | Dynamic or Static |

The list can be filtered (by pool, type, search by IP/MAC/hostname) and sorted. Dynamic leases can be deleted manually, the address is then immediately available again.

Leases are persisted to disk every 5 minutes and on shutdown.

## Event log

Under **Events** JustDHCP logs all DHCP activity:

| Event | Meaning |
|---|---|
| **Discover** | Client is looking for a DHCP server |
| **Offer** | JustDHCP offers an address |
| **Request** | Client requests the offered address |
| **Ack** | JustDHCP confirms the assignment |
| **Release** | Client voluntarily releases the address |
| **Decline** | Client declines the address (e.g. conflict detected) |
| **Expire** | Lease has expired |
| **Conflict** | Address conflict detected (see below) |

Each entry shows timestamp, involved MAC/IP, pool and details. The list can be filtered by event type, time range and pool.

## Conflict detection

Before every address assignment JustDHCP sends an ICMP ping to check whether the address is already in use. If a device responds the address is skipped and the conflict is logged in the event log. The client receives the next free address.

Conflict detection protects against duplicate IPs when a device has a static IP within the pool range or when another DHCP server was accidentally left active. A conflicting address is blocked for an hour, and at most five addresses are tried per request.

Addresses a device already holds are not checked: it would answer its own ping. Renewals and static assignments therefore run without any wait.

If the container may not send ICMP, the check is not possible. JustDHCP then hands out addresses as it would without conflict detection, says so on the JustDHCP page and logs it once.

The switch applies to the whole server, not per pool. In networks with many clients, switching it off speeds up assignment because the ping timeout goes away.

## DNS integration

With the **DNS registration** switch JustDHCP creates an A record for every assigned lease. A device is then reachable by its hostname right away, with nobody maintaining the record by hand.

- What is written is an **A record** in the zone `dhcp`, so `hostname.dhcp`.
- The zone is fixed and cannot be changed. If it does not exist, JustDHCP creates it with the first record.
- The TTL is **60 seconds**, so an address change reaches the network quickly.
- There is no **PTR record** (reverse lookup from IP to hostname).
- On lease **expiry** and **release** the record is removed again, and so it is when a lease is deleted on the JustDHCP page.

The name is the hostname the client reports, first label only and in lower case: `Laptop.fritz.box` becomes `laptop.dhcp`. If a client reports no hostname, or the name holds characters other than `a-z`, `0-9` and hyphen, no record is created.

## PXE/TFTP boot

For network boot (PXE) two additional options can be set per pool:

- **Next Server** (DHCP option 66): the IP of the TFTP server, e.g. `192.168.10.5`
- **Boot Filename** (DHCP option 67): the path to the boot file, e.g. `pxelinux.0` or `grub/grubx64.efi`

This lets you build an installation server that automatically boots new machines over the network. Set the PXE options only on the pool from which the machines to be booted get their address.

## Vendor/client class matching

Pools and options can be assigned by device type. DHCP clients send vendor class (option 60) and client class identifiers in their requests that describe the device type.

Examples:

| Vendor Class | Device Type |
|---|---|
| `MSFT 5.0` | Windows client |
| `android-dhcp-*` | Android device |
| `udhcp` | Embedded Linux |
| `PXEClient:Arch:00000` | PXE boot client (BIOS) |

Under **Edit pool > Vendor/Client Class** you enter one or more strings. If a client's request matches it receives an address from this pool instead of the default pool.

Typical use: automatically route PXE clients to a boot pool with TFTP options while all others get the regular pool.

## DHCP relay

JustDHCP supports relay agents for cross-VLAN address assignment. In a network with multiple VLANs not every VLAN needs its own DHCP server. Instead a relay agent (usually the router) forwards DHCP requests.

How it works:

1. The router in VLAN 20 forwards DHCP requests to JustDHCP and sets the **giaddr** (Gateway IP Address) to its IP in VLAN 20, e.g. `192.168.20.1`.
2. JustDHCP identifies the source subnet from the giaddr and selects the matching pool.
3. The response goes back through the relay agent to the client.

For this to work a pool must exist for each subnet with a range in the correct subnet:

```
Pool "Office":   192.168.10.100 - 192.168.10.200   (VLAN 10)
Pool "Guests":   192.168.20.100 - 192.168.20.150   (VLAN 20)
```

Local clients (without relay) are assigned to the pool matching the interface subnet.

## HA/cluster

In a cluster the DHCP server runs exclusively on the primary node. Leases are stored locally and replicated to followers. On failover the new primary takes over with the last synchronized leases.

What is synchronized:

- Pools, options and exclude ranges
- Static assignments
- Active leases

Pools and static assignments change rarely and are synchronized immediately. Active leases are transferred periodically. After a failover it may briefly happen that a lease is not yet known on the new primary. The client renews its lease in that case.

Update all nodes first, then enable JustDHCP. Older nodes without multi-pool support cannot take over the service.

## Docker

DHCP needs access to the physical network. In Docker that means:

```yaml
services:
  justdns:
    image: ghcr.io/bonderaustriaAT/justdns:latest
    network_mode: host
    # ...
```

`network_mode: host` is the default since v0.59.1-rc2. In bridge mode DHCP does not work because broadcast packets (255.255.255.255) do not reach the container.

With `network_mode: host` JustDHCP sees all host interfaces. Select the correct interface under **Settings** if the host has multiple.

## Troubleshooting

### Client does not get a lease

1. **Another DHCP server active?** Check whether the router or another device is serving DHCP. Two DHCP servers on the same network cause conflicts.
2. **Correct interface?** Under **Settings** verify that JustDHCP is listening on the interface the clients are connected to.
3. **Docker bridge mode?** DHCP requires `network_mode: host`.
4. **Pool full?** When all addresses in the pool are assigned new clients cannot get a lease. Expand the pool or shorten the lease duration.
5. **Firewall?** Ports 67 (server) and 68 (client) must be open on UDP.

### Client gets the wrong IP or pool

1. **Static assignment?** Static leases take priority. Check under **Static** whether an assignment exists for the MAC.
2. **Vendor class?** If a pool is bound to a vendor class only matching clients land there.
3. **DHCP relay?** With relay check the giaddr. The pool must match the giaddr's subnet.
4. **Exclude range?** The desired IP might be in an excluded range.

### Address conflict

Check conflict detection in the event log. Typical causes:

- A device has a static IP within the pool range but is not registered as a static assignment.
- A second DHCP server was temporarily active.
- A device was moved to a different subnet but still holds its old lease.

### DNS records missing

1. **Switch on?** Check DNS registration on the JustDHCP page.
2. **Hostname present?** Clients that report no hostname do not get a record.
3. **Zone `dhcp` present?** Check under JustZone whether the zone exists and is enabled.

## Notes

- Changes to pools, options or gateway take effect on the next lease renewal. For immediate effect delete the affected lease manually.
- Leases are stored in `dhcp-leases.json` in the data directory and are part of the [backup](backup.md).
- Pool configuration is in `dhcp-pools.json`, static assignments in `dhcp-static.json`.
