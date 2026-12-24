# JustSpeed

*A German version of this guide is available at [justspeed.de.md](justspeed.de.md).*

JustSpeed is JustDNS's built-in speed test module. It measures download, upload, latency, jitter and packet loss periodically or on demand via public LibreSpeed servers and displays the history directly in the dashboard.

## Enabling

Enable the module under **Modules > Overview** on the **JustSpeed** card. The **JustSpeed** page then appears in the navigation.

### Consent for external data use

On the first visit JustSpeed shows a notice explaining which data is sent to external services:

- **Public IP address** to the servers on the public LibreSpeed list (latency pre-test) and to the selected LibreSpeed server (test execution)
- **Bandwidth test data** (download/upload streams) to the LibreSpeed server

No DNS data, device names or internal network data is transmitted. Results are stored locally on the JustDNS system.

No test runs without consent.

## Manual test

Click **Run now** to start a single speed test. JustSpeed automatically selects the server with the lowest latency. The result shows download, upload, latency, jitter and the server name.

The measurement follows the methodology of the RTR-Netztest: three parallel connections, a 2 second pretest and a 7 second measurement window per direction. The pretest warms up the connections and determines the upload block size; it does not count towards the result. A test therefore takes about 25 seconds.

For the upload, only blocks confirmed by the server are counted. Counting bytes as they are handed over instead would include data still sitting in the send buffer of the device or the router that has not yet left the line. On connections with a weak upload this made the value come out far too high.

While the test runs, the page shows live values: the current phase (looking for a server, latency, download, upload), a progress bar and the values measured so far for download, upload and latency. They refresh twice a second.

## Schedule

Under **Schedule** you can plan automatic tests:

- **Weekdays**: Toggle individually (Mon-Sun) or all at once via the Daily switch
- **Times**: Add multiple times in 30-minute increments as tags

The mini preview shows scheduled tests as dots on a weekly overview.

## Expected speed and threshold

Under **Settings** enter the download and upload speeds (Mbit/s) promised by your provider. The threshold (default 80 %) determines when a result is flagged:

- **Green**: above the expected speed
- **Yellow**: between threshold and expectation
- **Red**: below the threshold

## Notifications

When **Notify** is active, JustSpeed sends a warning via your configured channels (webhook, Telegram, mail, ntfy) when the speed falls below the threshold. There is at least one hour between two warnings.

## Server selection

- **Auto**: LibreSpeed server with the lowest latency, pre-test against all servers on the public list
- **Custom server**: URL of your own LibreSpeed instance, e.g. on the LAN. No data leaves your network then.

## Cluster behaviour

Only the primary node runs speed tests. If it goes offline, exactly one follower takes over. Results are distributed to all nodes via HA sync, so every node shows the full history.

## DNS bypass

The domains JustSpeed needs for operation (LibreSpeed, Hetzner fallback) are automatically allowed even if they are on a block list. These system-level exceptions are not shown in the allowlist UI and do not appear in the query log.

## Data retention

Results are kept for 365 days. Older entries are removed automatically.
