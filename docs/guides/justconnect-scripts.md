# JustConnect Scripts

*A German version of this guide is available at [justconnect-scripts.de.md](justconnect-scripts.de.md).*

Scripts let you run shell commands on one or more servers at once and compare the results per host.
The **Scripts** button in the header of the JustConnect page opens the management view.

| Feature | Details |
|---|---|
| **Script management** | Name, description, shell (Bash/sh), timeout, code editor |
| **Parameters** | Built-in variables (`{{hostname}}`, `{{ip}}`, `{{user}}`, `{{port}}`) and custom ones with input fields |
| **Multi-host** | Run a script on selected or all hosts in parallel |
| **Results** | Table showing status per host, detail panel with stdout/stderr |
| **Schedule** | Optional cron schedule with click-together UI (hourly, daily, weekly, monthly) |

## Permissions

Only **admins** can create, edit, delete, and run scripts.
Each target host must have a stored credential (key or password).

## Creating a script

1. Open **JustConnect** and click **Scripts** in the header.
2. Click **+ New Script**.
3. Enter a name, choose the shell, and set the timeout.
4. Write the command in the code field. Available variables:
   - `{{hostname}}` host name
   - `{{ip}}` address
   - `{{user}}` SSH username
   - `{{port}}` port
   - Custom parameters appear as `{{key}}` and are prompted before execution.
     Each parameter has a **key** and a **label** for display.
     Optionally set a **default value** and the **required** flag.
     When a parameter has a default value, the input field is pre-filled on execution;
     the user can override it. If the input stays empty, the default value is used.
     When **required** is on, the user must enter a value before running the script.
5. Optionally enable a schedule and select target hosts.
6. Click **Save**.

## Running a script

Click a script in the list. A dialog opens with host selection and parameter input.
Select the hosts (or all) and click **Run**.

For a single server there is a shortcut: right-click the server in the list on the left to open a
menu with **Connect**, **Edit** and every script you have created. Clicking a script opens the same
dialog with that server already selected.

The result view follows along live. While a host is still working the **LIVE** tag sits at the top,
next to it a line counts the hosts by **OK**, **Fehler** and **Laeuft**.

On the left there is a table with host, status and duration. Clicking a row opens the detail panel on
the right with the **stdout** and **stderr** tabs. Output appears line by line while the script runs
and scrolls along, a cursor marks the host still working. The view can be closed at any time.

| Status | Meaning |
|---|---|
| OK (green) | Exit code 0 |
| Error (red) | Exit code != 0 |
| Timeout (yellow) | Time limit exceeded |
| Unreachable (red) | Connection failed |

## Schedule

When creating or editing a script you can enable a cron schedule.
Click together the frequency (hourly, daily, weekly, monthly) and time.
A cron expression is generated in the background.

Below the schedule, select which hosts the script should run on automatically.
The schedule can be enabled or disabled at any time.

## Backup

Scripts are stored in `justconnect.json` and included in backups.
In an HA cluster they sync like connections and credentials.
