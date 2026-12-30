# JustConnect

*A German version of this guide is in [justconnect.de.md](justconnect.de.md).*

JustConnect opens SSH sessions to the devices in your home network right in the browser. JustDNS
builds the SSH connection itself and hands the terminal to the browser. There are no extra logins:
who may open which device is decided per JustDNS user.

| What | How |
|---|---|
| **Terminal in the browser** | several sessions side by side as tabs |
| **Rights** | per folder and per JustDNS user, a single device can override them |
| **Stored credentials** | SSH keys (generate or import) and passwords, encrypted, never shown again |
| **Host key check** | the fingerprint is confirmed on first connect, a changed key blocks |
| **Second factor** | optional TOTP once when opening JustConnect |
| **Scripts** | commands on several devices at once, on a schedule if wanted (admins only) |
| **Files (SFTP)** | browse directories, upload/download files, rename, delete |

JustConnect speaks SSH (terminal and SFTP file transfer).

## Turning it on

Switch the module on under **Modules → Overview** on the **JustConnect** card. The **JustConnect**
page then appears under **Devices**. While the module is off, no session opens and nothing can be
changed; saved connections stay.

## Who may do what

JustConnect only knows the users from JustDNS (see [Users, roles and MFA](users-roles-mfa.md)).

- **Admins** see and change everything except other users' private connections, create folders and shared access, and set the rights.
- Rights are given **per folder** and per user, in three steps:
  - **Connect**: may open a session and type the password by hand.
  - **Use credentials**: connects with the stored access without ever seeing it.
  - **Manage**: creates and changes devices in the folder and confirms new host keys.
- A single device can get **its own rights** instead of the folder's (switch *Own rights for this
  device*).
- **Editors** can also keep **private** connections and private access that only they see.
- **Viewers** only see the devices a folder or device grants them.
- API tokens cannot use JustConnect.

The rights matrix is under **Credentials and rights → Rights**. Admins rename a folder with the pen
next to its name in the list; an empty folder can be deleted there too.

## A new connection

**Connection** at the top right opens the dialog. Type an IP or a name from the local network into
**Device or address**. While you type, JustConnect suggests matching entries from your device list
and from [JustPort](justport.md); *Use … directly* takes exactly what you typed.

The **Port** field starts empty with 22 as placeholder, because SSH also runs on other ports. Only
once you enter a port does JustConnect check whether it answers (*Port 22 is reachable* or *does not
answer*). The check only opens a TCP connection, it does not log in.

Then set the **User** on the device, the **Place** (**Folder** or **Private**) and how to log in:
**Stored credential** or **Ask on every connect**. *Save and connect* opens the session right away.

In the list on the left every device shows whether its saved port answers: a green ring for
reachable, red for not reachable. This is checked again every minute while the page is open. An
open session shows its own state instead.

## First connect and host keys

On the first connect JustConnect shows the device's fingerprint (for example
`ssh-ed25519 SHA256:…`). Compare it with the one on the device and confirm with *Trust and
connect*. Only users with **Manage** on the device may confirm.

If the fingerprint changes later, JustConnect blocks the connection. When the change is expected
(device reinstalled), someone with **Manage** uses *Forget host key* in the device dialog and
confirms the new one. Changing the address or the port forgets the key as well.

## Credentials

Under **Credentials and rights → Credentials** you create stored credentials:

- **Generate key**: JustDNS creates an Ed25519 key. Copy the shown line into
  `~/.ssh/authorized_keys` on the device. The private part never leaves JustDNS.
- **Import key**: a private key in OpenSSH or PEM format, with its passphrase if it has one.
- **Password**: for devices that only allow passwords.

Shared credentials are created and attached to devices by admins, and used by everyone a folder
gives *Use credentials*. When someone else changes the address, port, user or folder of such a
device, the shared credential is removed from it. Private credentials belong to one user. After saving, keys and passwords are never shown again, not even to
admins; *Replace* sets a new secret, *Rename* only changes the name.

## Second factor when opening JustConnect

Under **Credentials and rights → Security** an admin can require a TOTP code. It is off by default.
With it on, JustConnect first shows *Unlock JustConnect*. After one valid code any number of
sessions open without a new code until you sign out, at most 12 hours. A new sign-in asks again.
Users without two-factor sign-in cannot open a session until they set it up in their account.

In a cluster the unlock holds for the node you are signed in to.

## Behind a reverse proxy

The terminal runs over a WebSocket (`/api/connect/ws`). When you open JustDNS through a reverse
proxy (for example Nginx Proxy Manager, Traefik or Caddy), the proxy must pass WebSockets through
for that host. On nginx style proxies the switch is usually called *WebSockets Support*; set by
hand these are the headers `Upgrade` and `Connection: upgrade`. The proxy must also pass the
original `Host` on or set `X-Forwarded-Host`.

Without it the page opens normally, but every session stops right away with *The WebSocket to
JustDNS did not open*. JustDNS writes the exact reason to its log, the lines start with
`JustConnect: WebSocket` or `JustConnect: no WebSocket upgrade`.

## Copy and paste

The terminal supports these keyboard shortcuts:

| Action | Windows / Linux        | macOS      |
|--------|------------------------|------------|
| Copy   | `Ctrl + Shift + C`     | `Cmd + C`  |
| Paste  | `Ctrl + Shift + V`     | `Cmd + V`  |

Right-clicking selected text copies it to the clipboard.
Right-clicking a word selects it.

## Scripts

Admins can run shell commands on several devices at once. The **Scripts** button in the header opens
the management view; the output follows along live per host. Right-clicking a device in the list
offers the scripts you created for that device. Everything else is in
[JustConnect Scripts](justconnect-scripts.md).

## Files (SFTP)

Besides the terminal JustConnect offers a file manager via SFTP. Right-click a device and choose
**Files** to open a new tab with the directory view. A confirmed host key and a stored credential
(not password-on-connect) are required.

| Action | How |
|---|---|
| **Change directory** | double-click a folder or use the breadcrumb path |
| **Download a file** | double-click a file or right-click → Download |
| **Upload** | *Upload* button or drag-and-drop into the list |
| **New folder** | *New folder* button, type a name |
| **Rename** | right-click → Rename |
| **Delete** | right-click → Delete |

The file size limit defaults to 100 MB per file. The `sftp_max_file_size` setting in the module
configuration changes this value.

Every SFTP access is recorded in the audit log.
## SSH agent forwarding

If your local machine has an SSH agent (e.g. ssh-agent, Pageant), JustConnect can forward it to
the remote host. This lets you connect from there to further hosts using your local keys without
storing private keys on the remote. Enable **Forward SSH agent** in the host dialog.

## Keyboard-interactive auth

JustConnect supports keyboard-interactive authentication. When the SSH server sends a challenge
(e.g. a 2FA prompt), a dialog appears in the terminal with the server's questions. This works
automatically as a fallback after password authentication.

## Session recording

You can enable recording per host. Activate **Record session** in the host dialog. The recording
captures input and output with timestamps in asciicast v2 format (JSONL). Recordings are available
under **Settings > JustConnect > Recordings** and can be downloaded or deleted. Only administrators
can see recordings of other users.

## Limits

| Object | Maximum |
|---|---|
| Folders | 100 |
| Hosts | 1 000 |
| Credentials | 500 |
| Grants | 200 |
| Scripts | 100 |
| Script content | 64 000 characters |
| Parameters per script | 20 |
| Open sessions per user | 8 |
| Open sessions total | 32 |
| Script output per host | 512 KB |

- Only addresses in the local network: `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`,
  `100.64.0.0/10` and IPv6 `fc00::/7`. A name must resolve to such an address.
- A session without input for an hour is closed.
- Recordings are only saved when **Record session** is enabled for the host. The
  [audit log](users-roles-mfa.md#the-audit-log-administrators) still notes who opened or closed a
  session, changed devices, folders or access, and trusted or forgot a host key.

## Backup and high availability

A [backup](backup.md) contains JustConnect completely: folders, connections, rights, trusted host
keys and the stored keys and passwords. In a [cluster](high-availability.md) all of it syncs to
every node over the encrypted node sync, so a connection works from every node. A session always
runs on the node you are signed in to.
