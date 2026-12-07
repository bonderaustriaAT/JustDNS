# Benachrichtigungen

*Die englische Fassung dieses Leitfadens steht in [notifications.md](notifications.md).*

JustDNS kann sich **von selbst bei dir melden**, wenn im Netz etwas Aufmerksamkeit
braucht, statt darauf zu warten, dass du es im Dashboard bemerkst. Einschalten, einen
Webhook hinterlegen — und JustDNS schickt eine kurze Nachricht, wenn eine Cluster-Node
ausfällt, eine neue Version bereitsteht, ein TLS-Zertifikat bald abläuft, bei einem
einzelnen Gerät plötzlich verdächtig viel geblockt wird, ein Gerät ein beobachtetes Land oder
Netz kontaktiert oder der Phishing-Schutz anschlägt.

Alles wird unter **Einstellungen → Benachrichtigungen** konfiguriert. Es gibt kein
separates Konto und keinen Cloud-Dienst dazwischen: JustDNS sendet direkt an den von dir
gewählten Webhook, von jeder Node aus. Benachrichtigungen sind eine **Admin**-Einstellung
und bleiben aus, bis du **Benachrichtigungen senden** einschaltest.

## Kanal wählen

JustDNS stellt über einen **Webhook** zu — eine URL, die per HTTP-POST eine Nachricht
empfängt. Wähle das **Format** passend zu deinem Empfänger:

- **Generisch / ntfy (JSON)**: ein schlichter `{ "event", "title", "message" }`-Body. Das nehmen
  [ntfy](https://ntfy.sh), [Gotify](https://gotify.net) und die meisten selbstgehosteten
  Empfänger an. Die einfachste Wahl und ein guter Standard.
- **ntfy (Klartext)** — die Nachricht als Klartext-Body mit dem Titel als
  `Title`-Header, wie ntfys eigenes Publish-Format.
- **Slack** und **Discord** — deren *Incoming-Webhook*-Format. Lege im Kanal einen
  Incoming-Webhook an, füge dessen URL ein, und die Nachrichten landen in diesem Kanal.
- **Telegram** — sprich mit [@BotFather](https://t.me/BotFather), um einen Bot anzulegen,
  trage dessen **Token** ins Feld **Bot-Token** und die **Chat-ID** der Person oder Gruppe
  ins Feld **Chat-ID** ein (eine Zahl, negativ für Gruppen).

Die URL (bzw. der Telegram-Token) enthält oft ein Geheimnis, darum ist das Feld wie ein
Passwort **maskiert**. Gespeichert und gesendet wird trotzdem normal — die Maskierung ist
nur auf dem Bildschirm.

Mit **Test senden** verschickst du eine einzelne Nachricht mit deinen gespeicherten
Einstellungen. Erst speichern (das Formular sichert sich kurz nach dem Tippen von selbst),
dann senden: Der Test nutzt die gespeicherte Konfiguration, nicht das ungespeicherte
Formular. Lehnt der Webhook die Nachricht ab, bekommst du den Fehler direkt angezeigt und
kannst URL oder Format korrigieren, bevor du dich darauf verlässt.

## Worüber JustDNS dich informiert

Sechs Ereignisse, jedes einzeln ein- oder ausschaltbar:

- **Node ausgefallen / wieder da** — eine Node in deinem
  [Hochverfügbarkeits](high-availability.de.md)-Cluster antwortet ihren Peers nicht mehr.
  Du bekommst eine Nachricht beim Ausfall und eine weitere bei der Rückkehr, sodass ein
  kurzer Aussetzer und ein echter Ausfall unterscheidbar sind. Standardmäßig an.
- **Update verfügbar** — eine neue JustDNS-Version ist veröffentlicht und lässt sich über
  die Seite [Updates](updates.de.md) einspielen. Standardmäßig an.
- **Zertifikat läuft bald ab** — ein gespeichertes TLS-[Zertifikat](certificates.de.md)
  liegt innerhalb seiner **Vorwarnzeit** vor dem Ablauf (**Vorwarnzeit (Tage)**,
  standardmäßig 14) oder ist schon abgelaufen. Der Anstoß, rechtzeitig zu erneuern, bevor
  DoT, DoH oder die [Blockseite](block-page.de.md) ein abgelaufenes Zertifikat ausliefern.
  Standardmäßig an.
- **Geräte-Traffic-Spike** — ein einzelnes Gerät wird in kurzer Zeit ungewöhnlich oft
  geblockt. Ein Gerät, das plötzlich Hunderte geblockte Anfragen macht, ist ein klassisches
  Zeichen für Malware, die zu Domains auf deinen Blocklisten „nach Hause telefoniert“. Das
  ist eine **Heuristik**, darum **standardmäßig aus**, mit zwei Stellschrauben: der
  **Schwelle** (Blocks pro Gerät, standardmäßig 100) und dem **Fenster** (Minuten,
  standardmäßig 10). Fang großzügig an und zieh es enger, sobald du das Normalmaß deines
  Netzes kennst.
- **Beobachtetes Land/Netz kontaktiert**: eine Antwort löste in ein Land oder Netz auf,
  das du auf der [Weltkarte](world-map.de.md) als beobachtet markiert hast, global oder für
  ein Gerät oder eine Gruppe. Braucht die [GeoIP](geoip.de.md)-Datenbank. Standardmäßig
  aus; es markiert nur und blockt nichts.
- **Phishing-Treffer**: der [Phishing-Schutz](phishing.de.md) hat bei einem Namen gewarnt
  oder ihn geblockt. Diese Benachrichtigung wird auf der Seite Phishing-Schutz geschaltet
  (**Webhook-Benachrichtigung bei Treffern**), nicht in den Einstellungen, und braucht zuerst einen
  eingerichteten Webhook. Standardmäßig aus. Der Nachrichtentext ist deutsch.

## Wer was sendet — im Cluster

Jede Node wertet selbst aus und sendet ihre **eigenen** Benachrichtigungen, und jede Nachricht trägt
den **Namen** der sendenden Node als Präfix, damit du sie auseinanderhältst.
Node-Ausfall, Zert-Ablauf, Geräte-Spike und Phishing sind Dinge, die jede Node über ihre
eigene Welt weiß, also meldet jede ihr Eigenes. Auch die Prüfung auf beobachtete Netze liest
nur die eigenen Anfragen der Node, nicht die von den anderen Nodes übernommenen Zeilen;
jeder Kontakt wird daher einmal gemeldet, von der Node, die ihn beantwortet hat. „Update verfügbar“ ist auf jeder Node identisch; damit
du es nicht pro Node bekommst, **sendet es nur eine Node**, die anderen bleiben still.

---

## Für die technisch Neugierigen

**Zugestellt** wird jede Benachrichtigung mit einem einzelnen blockierenden HTTP-POST, über denselben
`ureq`-Client, den der Cluster für den Peer-Sync nutzt. Jedes Format formt die Anfrage
anders: Generisch, Slack und Discord senden einen kleinen JSON-Body (`{event, title, message}`,
`{text}` bzw. `{content}`); ntfy sendet den Body als Klartext mit `Title`-Header; Telegram
postet an `https://api.telegram.org/bot<token>/sendMessage` mit Chat-ID und Text. Es gibt
keine Warteschlange und keinen Retry: Ein fehlgeschlagener Versand wird protokolliert, und
diese Benachrichtigung wird nicht erneut gesendet. Anfragen laufen nach 10 Sekunden in einen Timeout,
Weiterleitungen werden nicht verfolgt.

**Das Feld `event`** des generischen Formats nennt die Benachrichtigung in fester Form, damit eine
Automation reagieren kann, ohne den Text auszuwerten: `node_down`, `node_up`,
`sync_failing`, `sync_restored`, `update`, `cert_expiry`, `device_spike`, `watched_geo`,
`phishing` und `test` für **Test senden**. Titel und Nachricht bleiben wie bisher.

**Der Evaluator** ist ein Hintergrund-Thread, aus derselben Familie wie Update-Prüfung,
HA-Sync und Aufbewahrungs-Prune. Er wacht einmal pro Minute auf (ein Phishing-Treffer weckt ihn sofort) und vergleicht, wenn
Benachrichtigungen an sind, die aktuelle Welt mit einem kleinen In-Memory-Gedächtnis
dessen, worüber er zuletzt benachrichtigt hat — er feuert also auf **Übergänge**, nicht bei
jedem Tick:

- *Node ausgefallen* kommt aus dem HA-Peer-Roster — ein Peer gilt als down, wenn er einen
  verzeichneten Fehler hat **und** sein letzter erfolgreicher Sync älter als rund drei
  Sync-Intervalle ist. Die Benachrichtigung feuert, wenn ein Peer in diese Menge eintritt oder sie
  verlässt, nicht während er darin bleibt.
- *Update* feuert einmal pro neuer Versionszeichenkette, aus demselben Update-Snapshot, den
  die Updates-Seite liest.
- *Zert-Ablauf* wird aus der Not-After-Zeit jedes gespeicherten Zertifikats gegen die
  eingestellte Vorwarnzeit berechnet; es meldet einmal pro Zertifikat und erst wieder,
  nachdem das Zertifikat erneuert wurde (neue Not-After-Zeit) oder die Node neu gestartet
  ist.
- *Geräte-Spike* zählt per `GROUP BY client` über die geblockten Zeilen im Fenster, nur
  node-lokal (es liest die eigenen Zeilen dieser Node, nicht die clusterweite Vereinigung),
  betrachtet die 20 aktivsten Geräte und meldet ein Gerät über der Schwelle höchstens
  einmal pro Fenster, damit ein lautes Gerät dich nicht zuspammt.
- *Beobachtetes Netz* durchsucht die letzten fünf Minuten des Protokolls und meldet
  einmal pro Gerät und Netz pro Stunde.
- *Phishing* durchsucht die eigenen Zeilen dieser Node der letzten fünf Minuten und
  meldet einmal pro Gerät, Site (registrierbare Domain), Art und Modus pro Stunde,
  sodass eine offene Seite, die viele Sub-Hosts auflöst, nur eine Nachricht auslöst.

**Die Regel „nur eine Node sendet die Update-Benachrichtigung“** ist eine einfache Entdopplung: Die
Node mit der kleinsten erreichbaren Node-id im HA-Roster sendet die clusterweit identischen
Benachrichtigungen. Keine Wahl und kein gemeinsames Lock — nur eine deterministische Entscheidung, die
jede Node aus dem ohnehin vorhandenen Roster treffen kann, sodass genau eine sendet und der
Rest es überspringt.

**Die Konfiguration** reitet in den [Einstellungen](settings.de.md) mit, also synchronisiert
sie im Cluster wie jede andere Einstellung — jede Node ist sich über Kanal, Format und
aktive Ereignisse einig. Webhook-URL und Telegram-Token liegen in der `config.json` auf dem
`/data`-Volume, die wie die übrige Konfiguration [verschlüsselt abgelegt](secrets-at-rest.de.md)
wird. Die Webhook-URL ist ein schreibseitiges Geheimnis: `GET /api/settings` liefert sie
nur einem **Administrator**, für niedrigere Rollen wird sie geleert, und ein
**heruntergeladenes** Backup enthält sie nicht. Beim Einspielen eines solchen Backups
bleibt der auf der Node gesetzte Webhook erhalten; auf einer frischen Node trägst du ihn
nach dem Restore einmal ein. Als
Ziel sind außerdem **Link-local-/Cloud-Metadata-Adressen** (etwa `169.254.169.254`) gesperrt;
ein selbstgehostetes ntfy/Gotify im eigenen LAN bleibt erlaubt.
