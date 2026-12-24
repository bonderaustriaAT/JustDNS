<!--
SPDX-FileCopyrightText: 2026 JustDNS contributors
SPDX-License-Identifier: AGPL-3.0-or-later
-->

# DNS am Gerät einstellen

*The English version of this guide is at [dns-setup.md](/en/guides/dns-setup/).*

Damit JustDNS filtern kann, muss dein Gerät (oder dein Router) die
DNS-Anfragen an JustDNS schicken. Ersetze `JUSTDNS-IP` überall durch die
IP-Adresse des Rechners, auf dem JustDNS läuft (z. B. `192.168.1.100`).

## Im Router

Die einfachste Methode: **alle Geräte im Netz** sind sofort geschützt, ohne
dass du jedes einzeln anfassen musst.

1. Öffne die Weboberfläche deines Routers (meistens `192.168.1.1` oder
   `192.168.0.1`).
2. Suche die DNS-Einstellung — je nach Hersteller unter *Internet*, *LAN*,
   *DHCP-Server* oder *Netzwerk*.
3. Trage `JUSTDNS-IP` als **primären DNS-Server** ein. Den sekundären leer
   lassen oder ebenfalls auf `JUSTDNS-IP` setzen. Ein Fallback-DNS (z. B.
   `8.8.8.8`) umgeht den Filter, sobald JustDNS nicht erreichbar ist.
4. Speichern. Geräte übernehmen den neuen DNS bei der nächsten DHCP-Erneuerung
   (Neustart oder WLAN aus/ein beschleunigt das).

### Bekannte Router

| Router | Pfad |
|---|---|
| Fritz!Box | Internet > Zugangsdaten > DNS-Server |
| Unifi / EdgeRouter | Settings > Networks > (Netz) > DHCP Name Server |
| TP-Link | Advanced > Network > DHCP Server > Primary DNS |
| Netgear | Advanced > Setup > Internet Setup > DNS Address |
| Mikrotik | IP > DHCP Server > Networks > DNS Servers |

## Windows

1. **Einstellungen** > **Netzwerk und Internet** > **WLAN** oder **Ethernet** >
   Eigenschaften des verbundenen Netzwerks.
2. Bei **DNS-Serverzuweisung** auf **Bearbeiten** klicken.
3. Auf **Manuell** wechseln, **IPv4** einschalten.
4. Bevorzugter DNS: `JUSTDNS-IP`. Alternativer DNS: leer oder `JUSTDNS-IP`.
5. Speichern.

Oder per PowerShell (als Administrator):

```powershell
Set-DnsClientServerAddress -InterfaceAlias "WLAN" -ServerAddresses "JUSTDNS-IP"
```

## macOS

1. **Systemeinstellungen** > **Netzwerk** > verbundenes Netzwerk > **Details** >
   **DNS**.
2. Alle bestehenden Einträge entfernen.
3. `JUSTDNS-IP` hinzufügen.
4. **OK** > **Anwenden**.

Oder im Terminal:

```sh
sudo networksetup -setdnsservers Wi-Fi JUSTDNS-IP
```

## Linux

### systemd-resolved (Ubuntu, Fedora, Arch)

```sh
sudo resolvectl dns eth0 JUSTDNS-IP
```

Dauerhaft: in `/etc/systemd/resolved.conf` unter `[Resolve]` eintragen:

```
DNS=JUSTDNS-IP
```

Dann `sudo systemctl restart systemd-resolved`.

### /etc/resolv.conf (ohne systemd-resolved)

```sh
echo "nameserver JUSTDNS-IP" | sudo tee /etc/resolv.conf
```

## Android

1. **Einstellungen** > **Netzwerk und Internet** > **Privates DNS**.
2. Wähle **Hostname des privaten DNS-Anbieters** und trage deinen
   DoT-Hostnamen ein (z. B. `dns.example.com`), falls du
   [verschlüsseltes DNS](encrypted-dns.de.md) eingerichtet hast.

Ohne DoT: das verbundene WLAN antippen > **Erweitert** > **IP-Einstellungen**
auf **Statisch** > DNS 1: `JUSTDNS-IP`.

## iOS / iPadOS

1. **Einstellungen** > **WLAN** > blaues (i) neben dem verbundenen Netz.
2. **DNS konfigurieren** > **Manuell**.
3. Bestehende Server löschen, `JUSTDNS-IP` hinzufügen.
4. **Sichern**.

Für DoT/DoH: ein Konfigurationsprofil installieren, siehe
[Verschlüsseltes DNS](encrypted-dns.de.md).

## Prüfen

Öffne das JustDNS-Dashboard unter **Übersicht**. Sobald du auf dem
eingestellten Gerät eine Webseite öffnest, sollten Anfragen erscheinen. Falls
nicht:

- DNS-Cache leeren (`ipconfig /flushdns`, `sudo dscacheutil -flushall`,
  `sudo resolvectl flush-caches`).
- Prüfen, ob das Gerät die richtige IP hat: `nslookup example.com JUSTDNS-IP`.
- Manche Browser nutzen einen eigenen DoH-Resolver (z. B. Firefox). In den
  Browser-Einstellungen unter DNS/Sicherheit den systemeigenen DNS erzwingen.
