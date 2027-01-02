# Virtuelle DNS-Adresse (Cluster-VIP)

*Eine englische Fassung dieser Anleitung liegt in [cluster-vip.md](cluster-vip.md).*

Im Cluster kannst du eine **gemeinsame virtuelle IP-Adresse** konfigurieren, unter der
Clients immer den gesündesten Node erreichen. Der gewählte Node bindet die Adresse per
`ip addr add` und sendet Gratuitous-ARP-Pakete, damit das Netz den Wechsel sofort
mitbekommt. Fällt der haltende Node aus, übernimmt automatisch der nächstbeste.

## Voraussetzungen

| Bedingung | Warum |
|---|---|
| Linux-Container oder -Host | `ip addr add/del` und raw AF_PACKET (GARP) sind Linux-only. |
| `CAP_NET_ADMIN` | Nötig zum Binden der Adresse. Docker: `--cap-add=NET_ADMIN`. LXC: standardmäßig vorhanden. |
| Host-Netzwerk (Docker) | Im Bridge-Modus landet GARP nicht im physischen Netz. |
| Freie IPv4-Adresse im selben Subnetz | Die VIP darf keinem anderen Gerät gehören. |

## Einrichtung

1. Öffne **Hochverfügbarkeit → Virtuelle DNS-Adresse**.
2. Trage die gewünschte **IPv4-Adresse** ein (z. B. `192.168.1.200`).
3. Optional: Gib das **Netzwerkinterface** an. Leer = automatisch (Default-Route).
4. **Speichern**.
5. Auf jedem Node, der an der Election teilnehmen soll: Schalte **Nimmt an VIP-Election teil** ein und setze die **Priorität** (0–255, niedrig = bevorzugt).

Die VIP bedient ausschließlich DNS-Ports (53, 853, 8443). Das Web-UI ist darüber nicht erreichbar.

## Election

Die Wahl ist **deterministisch**, ohne Abstimmungsprotokoll:

- Alle Nodes mit aktivierter VIP-Teilnahme werden nach Priorität (aufsteigend) und Node-ID (aufsteigend) sortiert.
- Der erste gesunde Node in der Liste gewinnt.
- Der neue Halter wartet 5 Sekunden (Claim-Delay), bevor er die Adresse bindet.

### Quorum

- **2 VIP-Nodes:** Kein Quorum nötig — der gesündeste gewinnt direkt.
- **3+ VIP-Nodes:** Quorum (>50 % erreichbar) nötig. Wird das Quorum nicht erreicht, gibt der Halter die Adresse frei, um Split-Brain zu vermeiden.

## Zustandsmaschine

| Status | Bedeutung |
|---|---|
| Deaktiviert | Keine VIP konfiguriert oder Node nimmt nicht teil. |
| Bereit | VIP aktiv, Node wartet auf Election-Gewinn. |
| Wird übernommen | Node hat die Election gewonnen, wartet 5 s vor dem Binden. |
| Halte Adresse | Node hat die VIP gebunden und sendet GARP. |
| Wird freigegeben | Node gibt die Adresse ab (z. B. Quorum verloren). |
| Nicht verfügbar | CAP_NET_ADMIN fehlt oder Interface nicht nutzbar. |

## Warnungen

- **CAP_NET_ADMIN fehlt**: Container mit `--cap-add=NET_ADMIN` starten.
- **Docker-Bridge erkannt**: VIP funktioniert nur mit `--network=host`.

## API

| Methode | Pfad | Beschreibung |
|---|---|---|
| GET | `/api/ha/vip` | VIP-Status, Halter, eligible Nodes |
| PUT | `/api/ha/vip` | VIP-Adresse + Interface setzen oder leeren |
| PUT | `/api/ha/vip/node` | Eigene Teilnahme + Priorität setzen |
