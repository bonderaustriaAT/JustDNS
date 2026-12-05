# Home Assistant

*Die englische Fassung dieser Anleitung steht in [home-assistant.md](home-assistant.md).*

Die **JustDNS-Integration für Home Assistant** zeigt die Zahlen von JustDNS in Home
Assistant und steuert es aus Dashboards und Automationen: Anfragen und Blocks der letzten
24 Stunden, Schutz an oder aus, Pause, Cache, Blocklisten, Updates und der Zustand jeder
Node im Cluster. Sie spricht nur mit deiner JustDNS-Node, über einen
[API-Token](users-roles-mfa.de.md#api-tokens), den du jederzeit widerrufen kannst. Keine
Cloud.

Die Integration liegt in einem eigenen Repository:
[bonderaustriaAT/justdns-homeassistant](https://github.com/bonderaustriaAT/justdns-homeassistant).
Dessen README listet alle Entitäten, Dienste und Optionen.

## Voraussetzungen

| | Mindestens |
|---|---|
| JustDNS | v0.56.0-rc18 oder neuer (Beta-Kanal) oder v0.56.0 oder neuer (Stable-Kanal) |
| Home Assistant | 2025.3 |
| HACS | 2.0 (in neueren Versionen **Marketplace**) |

Ältere JustDNS-Versionen kennen keine API-Tokens; die Einrichtung scheitert dann mit "Der
API-Token ist falsch oder wurde widerrufen." Zuerst unter **System & Diagnose**, Karte
**Update** aktualisieren ([JustDNS aktualisieren](updates.de.md)).

## 1. API-Token erstellen

In JustDNS **Konto > API-Tokens** öffnen. Im Cluster auf der Hauptnode; nach dem
nächsten Abgleich gilt der Token auf allen Nodes.

1. Einen Namen vergeben, zum Beispiel *Home Assistant*.
2. Die Rolle wählen. Sie bestimmt, was Home Assistant darf:

   | Rolle | In Home Assistant |
   |---|---|
   | Betrachter | Alle Zahlen und Zustände, nur lesen |
   | Bearbeiter | dazu *DNS-Cache leeren*, *Blocklisten aktualisieren* und der Dienst `allow_domain` |
   | Administrator | dazu der Schalter *Schutz*, die Pause-Buttons, die Dienste `pause` und `resume`, die Update-Entität und je anderer Cluster-Node ein Sensor |

3. Mit deinem Passwort bestätigen (und dem Zwei-Faktor-Code, falls aktiv).
4. **Token erstellen** und den Token sofort kopieren. Er beginnt mit `jdns_` und wird nur
   einmal angezeigt.

Nimm die niedrigste Rolle, die reicht. Ein Token darf nie mehr als dein eigenes Konto.

## 2. Integration installieren

1. In Home Assistant **HACS** (neuere Versionen: **Marketplace**) öffnen, oben rechts die
   drei Punkte, **Benutzerdefinierte Repositories**.
2. Repository `https://github.com/bonderaustriaAT/justdns-homeassistant`, Typ
   **Integration**, **Hinzufügen**.
3. Nach **JustDNS** suchen, **Herunterladen**, danach Home Assistant neu starten.

## 3. JustDNS hinzufügen

**Einstellungen > Geräte & Dienste > Integration hinzufügen > JustDNS**, dann die Adresse
des JustDNS-Dashboards (zum Beispiel `http://192.168.1.10:8080`) und den Token eintragen.

Bei mehreren Nodes jede Node als eigenen Eintrag mit demselben Token hinzufügen.
Änderungen (Pause, Cache, Listen, Freigabe) gehen automatisch an die Hauptnode, weil die
anderen Nodes nur Lesezugriffe annehmen. Erreicht Home Assistant die Hauptnode unter der
Adresse aus den Cluster-Einstellungen nicht, in den Optionen der Integration **Adresse
der Hauptnode** eintragen.

## Gut zu wissen

- **Zahlen** gelten für den ganzen Cluster und die letzten 24 Stunden, wie in der
  Übersicht von JustDNS, egal welche Node du einträgst.
- **Updates:** **Installieren** an der Update-Entität aktualisiert JustDNS mit der
  üblichen Sicherung. Im Cluster startet es das Cluster-Update auf der Hauptnode, alle
  Nodes werden nacheinander aktualisiert, die Hauptnode zuletzt. Braucht einen
  Administrator-Token und JustDNS v0.56.0-rc20 oder neuer.
- **Wer was drücken darf:** Die Dienste dürfen nur Home-Assistant-Administratoren
  aufrufen. Schalter und Buttons kann jeder Home-Assistant-Benutzer drücken, der sie auf
  einem Dashboard sieht; halte sie von Dashboards fern, die Kinder oder Gäste nutzen.
- **Audit-Log:** Änderungen aus Home Assistant stehen im
  [Audit-Log](users-roles-mfa.de.md#das-audit-log-administratoren) von JustDNS unter dem
  Konto des Tokens.
- **Widerrufen** unter **Konto > API-Tokens** sperrt Home Assistant sofort aus; Home
  Assistant fragt dann nach einem neuen Token.
- **Benachrichtigungen:** Webhooks von JustDNS haben ein Feld `event` (zum Beispiel
  `node_down`, `update`), praktisch für einen Webhook-Trigger in Home Assistant
  ([Benachrichtigungen & Alerts](notifications.de.md)).
