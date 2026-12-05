<div align="center">

<img src="assets/app-icon.png" width="112" alt="1Client app icon">

# 1Client

**A fast, native-feeling PostgreSQL and MySQL client for macOS,<br>with SSH tunnels and bastion hosts built in.**

[![CI](https://github.com/mahdimirhendi/1Client/actions/workflows/ci.yml/badge.svg)](https://github.com/mahdimirhendi/1Client/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![macOS 12+](https://img.shields.io/badge/macOS-12%2B-black?logo=apple)
![PostgreSQL and MySQL](https://img.shields.io/badge/databases-PostgreSQL%20%7C%20MySQL%20%7C%20MariaDB-336791)

</div>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/workspace-dark.png">
  <img src="docs/screenshots/workspace-light.png" alt="1Client: a SQL query with results, the schema sidebar and two open connections">
</picture>

1Client is a free, open-source database client for people who work with production databases
behind SSH. Connect directly, through one SSH server, or through a chain of jump hosts, with the
same ease. Every step of the connection is checked and explained when something fails, and every
connection is tagged with its environment so you always know where you are.

## Features

**Connect anywhere**
- PostgreSQL 12+, MySQL 5.7 / 8.x and MariaDB, with TLS (disable, prefer, require, or verify certificate).
- **Direct**, **SSH tunnel** or **bastion chain** (any number of jump hosts, like OpenSSH `ProxyJump`).
  Each hop signs in with the SSH agent (including 1Password's agent), a key file or a password.
  Tabs, databases and command-line queries on the same server share one SSH connection, so the
  agent is asked once, not for every tab.
- **Stays connected.** After sleep or a network change, the connection and its SSH tunnel are opened
  again by themselves before your next statement runs. A query that was cut off runs again; a write
  is never sent twice.
- Host keys are checked against `~/.ssh/known_hosts` with OpenSSH rules. A new server is trusted and
  added, like `ssh -o StrictHostKeyChecking=accept-new`. If a server's key changes, 1Client stops and
  shows the new fingerprint; **Replace Key and Retry** runs `ssh-keygen -R` for you and connects.
- **Test Connection** walks through every step (reach the host, verify its key, sign in, reach the
  database, sign in, open the database) and tells you which one failed, why, and what to try.
- **Switch databases** from the toolbar: pick another database on the same server and the tab moves
  there, through the same SSH tunnel. In the connection form, **Browse…** lists the databases you can
  open. On MySQL the sidebar shows the database you picked, or all of them.
- Paste a `postgres://` or `mysql://` URL to fill in the form, or open connections from other apps with a link.

**Write SQL**
- Syntax highlighting, find and replace, Format SQL, toggle comment and multiple cursors.
- Next-word suggestions that know your tables, columns and foreign keys
  (`JOIN customers c` → `ON o.customer_id = c.id`); Tab accepts.
- [Snippets](#snippets): type `sf` and press Tab for `SELECT * FROM`. ⌘L puts the cursor in the editor
  from anywhere.
- Run the statement under the cursor (⌘↵), the selection, or everything (⇧⌘↵), or use ▶ in the gutter.
- **Saved queries and history** in the sidebar, per connection: save a query with ⌘S, and double-click
  a saved query or anything you ran before to run it again. Search both with the filter box.
- Errors exactly as the server reports them: code, SQLSTATE, detail, hint, and the position underlined.

**Work with results**
- A fast virtualised grid with types under column names, or a paged JSON view.
- **Filter** tables without writing SQL: pick a column, an operator (`=`, `≠`, `<`, `>`, contains,
  starts with, in list, is NULL, …) and a value, and combine several with AND or OR. Or type the
  condition in SQL. Right-click a cell to filter by its value or exclude it.
- **Sort** by clicking a column header: numbers, dates and text all sort correctly. Tables opened
  from the sidebar are filtered and sorted by the server, so both cover the whole table.
- **Page** through big tables 200 rows at a time, and count the matching rows when you need the total.
- **Edit cells** in place, including setting nullable columns to `NULL`. Changes stay highlighted until
  you save (⌘S); they run as `UPDATE … WHERE <primary key>` in one transaction.
- Copy a value, a row, a row as JSON, a page or all rows, with a confirmation each time.

**See your schema**
- **Diagram canvases**: tables as cards with their columns and keys, and a line for every foreign key.
  Drag tables where you want them, add notes, and hide the tables or columns you don't need.
- Keep several canvases per connection: the whole database, tables matching a pattern (`billing_*`),
  tables you pick, or a table and its neighbours. Each keeps its layout, notes and zoom.
- Always up to date: tables and columns come from the database each time you look. New ones are
  marked NEW, dropped tables stay as a placeholder until you remove them, and a short note says
  what changed.
- Export a canvas as PNG or SVG.

**Command line**
- [`1client`](#command-line) runs SQL on your saved connections from a terminal and prints JSON.
  Passwords, SSH tunnels and approvals stay in the app. Each connection is Off, Allowed, or asks for
  Touch ID (or your Mac password) before every query, and can show you the rows before they are sent.

**Stay safe**
- Environment tags (Local, Staging, Production, or your own) with colors on every connection tab.
- *Ask before running writes* shows the exact SQL before anything changes; *Read-only session* refuses writes.
- Passwords are stored encrypted, or as 1Password `op://` references that are read when you connect.
  The eye button next to a password shows or hides it.

**Feels like a Mac app**
- Light, dark, or follow macOS. A short, real menu bar, and short right-click menus.
- Tabs like a browser: one tab per connection, with query and table tabs inside it.

## Screenshots

| | Light | Dark |
|---|---|---|
| **Query and results** | <img src="docs/screenshots/workspace-light.png" alt="Query editor and results, light"> | <img src="docs/screenshots/workspace-dark.png" alt="Query editor and results, dark"> |
| **Diagram canvases** | <img src="docs/screenshots/diagram-light.png" alt="A diagram canvas with tables, foreign key lines and a note, light"> | <img src="docs/screenshots/diagram-dark.png" alt="A diagram canvas with tables, foreign key lines and a note, dark"> |
| **Filters and query history** | <img src="docs/screenshots/filters-light.png" alt="Table filters and the query history, light"> | <img src="docs/screenshots/filters-dark.png" alt="Table filters and the query history, dark"> |
| **Connection through a bastion** | <img src="docs/screenshots/connection-light.png" alt="Connection sheet with two SSH hops, light"> | <img src="docs/screenshots/connection-dark.png" alt="Connection sheet with two SSH hops, dark"> |
| **Saved connections** | <img src="docs/screenshots/welcome-light.png" alt="Welcome window, light"> | <img src="docs/screenshots/welcome-dark.png" alt="Welcome window, dark"> |

## Install

### Download

1. Download the latest `1Client_<version>_universal.dmg` from
   [Releases](https://github.com/mahdimirhendi/1Client/releases/latest). It runs on Apple silicon and
   Intel Macs with macOS 12 or newer.
2. Open it and drag **1Client** into **Applications**.
3. Open 1Client from Applications. It isn't signed with an Apple Developer ID yet, so the first time
   macOS stops it. Allow it once:
   - **macOS 15 Sequoia and newer:** in the message, click **Done**. Open **System Settings** →
     **Privacy & Security**, scroll down to *Security*, click **Open Anyway** next to "1Client was
     blocked", and confirm with your password or Touch ID.
   - **macOS 12 to 14:** Control-click (or right-click) 1Client in Applications, choose **Open**, then
     click **Open** in the message.

   From then on it opens normally.

If macOS says *"1Client" is damaged and can't be opened*, the app is fine: macOS says this about
downloaded apps it can't verify. Clear the download flag in Terminal, then open it again:

```sh
xattr -dr com.apple.quarantine /Applications/1Client.app
```

### Build from source

You need macOS 12 or newer, the Xcode Command Line Tools (`xcode-select --install`),
[Rust](https://rustup.rs) 1.90+ and [Node.js](https://nodejs.org) 22.12+.

```sh
git clone https://github.com/mahdimirhendi/1Client.git
cd 1Client
npm install
npm run app        # builds 1Client.app and copies it to /Applications
```

`npm run dmg` builds a disk image instead (in `target/release/bundle/dmg/`).

## Getting started

1. Click **New Connection…** (⌘N), pick PostgreSQL or MySQL, and fill in the server, or paste a URL.
   **Browse…** next to Database lists the databases on the server.
2. Under **Connect via**, choose *Direct*, *SSH Tunnel* or *Bastion Host* and add your hops. Enter the
   database host as the last hop sees it (often `localhost` or a private IP).
3. Pick an environment and the safety options, then click **Test Connection**.
4. **Save and Connect**. Double-click a table in the sidebar to browse it, or write SQL and press ⌘↵.
   Click the database name at the top left to switch to another database on the same server.
   Click **Diagram** at the top right to see the tables and how they link.

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| ⌘N | New connection |
| ⌘T / ⌘W | New query tab / close tab |
| ⌘1 … ⌘8, ⌘9 | Show tab 1 to 8, or the last tab |
| ⇧⌘] / ⇧⌘[ (or ⌃Tab / ⌃⇧Tab) | Next / previous tab |
| ⌘↵ / ⇧⌘↵ | Run statement or selection / run everything |
| ⌘L | Put the cursor in the SQL editor (opens it, or a query tab, when needed) |
| ⌘E | Show or hide the SQL editor |
| ⌘R | Run the tab's query again (refresh); in the diagram, read the tables again |
| ⇧⌘D | Switch between the query tabs and the diagram |
| ⌘+ / ⌘− / ⌘0 | Diagram: zoom in / zoom out / zoom to fit |
| ⌫ | Diagram: hide the selected table from the canvas |
| ⌘F | Find and replace in the editor; in a table tab, jump to the filter |
| ⇧⌘F / ⌘/ | Format SQL / toggle comment |
| ↩ or double-click | Edit the selected cell |
| Double-click a foreign key value | Open the row it points to, in its table's tab |
| ⌘⌫ | Set the selected cell to `NULL` |
| ⌘S | Save the query (in the editor) or the edited cells (in the grid) |
| ⌘C | Copy the selected cell |

## Snippets

Type a snippet's name at the start of a statement and press Tab. Its placeholders are selected one
after another: type over each one, then press Tab for the next. Snippets also appear in the
suggestion list as you type.

| Name | Expands to |
|---|---|
| `sf` | `SELECT * FROM table` |
| `sfw` | `SELECT * FROM table WHERE condition` |
| `sc` | `SELECT count(*) FROM table` |
| `scg` | `SELECT column, count(*) FROM table GROUP BY column ORDER BY count(*) DESC` |
| `sd` | `SELECT DISTINCT column FROM table` |
| `ii` | `INSERT INTO table (columns) VALUES (values)` |
| `us` | `UPDATE table SET column = value WHERE condition` |
| `df` | `DELETE FROM table WHERE condition` |
| `cte` | `WITH name AS (query) SELECT * FROM name` |
| `lj` | `LEFT JOIN table ON condition`, inside a statement |

## Command line

`1client` runs SQL on your saved connections from a terminal and prints the result as JSON, for you,
your scripts and your AI agents. It never sees a password: it asks the running 1Client, which connects
with what it has saved (1Password references and SSH hops included). Install it once with
**1Client › Install Command Line Tool…**, which adds `/usr/local/bin/1client` (macOS may ask for your
password).

```sh
1client                                   # pick a connection and a database, then type SQL
1client list                              # the connections you can use
1client databases shop                    # the databases on its server
1client tables shop                       # tables and views, with columns, keys and references
1client query shop "SELECT id, email FROM customers LIMIT 2"
1client query shop/analytics < report.sql # another database on the same server
```

```json
[{ "id": 1, "email": "ada@example.com" }, { "id": 2, "email": "alan@example.com" }]
```

A connection can be used only when you open it to the command line: edit it and set **Command line**
to *Allowed*, or *Ask each time*. With *Ask each time*, every query waits for you: a panel comes up
with the app that asks (Terminal, your editor, …), the connection, the database and the query, and
you confirm with Touch ID or press Deny. For a query that only reads, **Show Data First** runs it
after Touch ID and shows you the rows; a second Touch ID sends exactly those rows, and Deny sends
nothing. Queries that arrive together are asked one after another. Without Touch ID at hand, macOS
asks for your password instead. New connections start *Off*. *Read-only session* applies to the
command line too; *Ask before running writes* is for the app. Queries from the command line are kept in the connection's
history, marked *command line*. If the app isn't running, `1client` starts it in the background.

`1client help` is the complete manual: the commands, the JSON they print, and the exit codes.

### Use it from an AI agent

Give your agent this one instruction, and it can find your databases, read their tables and run
queries without ever handling a password:

> To work with my databases, use the `1client` command in the terminal. Run `1client help` first; it
> explains everything. Never ask me for database passwords.

Set the connections it may use to *Ask each time* to approve each of its queries with Touch ID, and
turn on *Read-only session* where it should only read.

## Open a database from another app

1Client registers the `oneclient`, `postgresql`, `postgres`, `mysql` and `mariadb` URL schemes, so
scripts, internal tools and other apps can open a connection in it:

```sh
open "oneclient://open?url=postgresql%3A%2F%2Fuser%3Apass%40127.0.0.1%3A5432%2Fdb&name=My%20DB"
open -b app.oneclient.desktop "postgresql://user:pass@127.0.0.1:5432/db"
```

The link opens a new connection tab and connects. It is kept in memory only, password included,
until you click **Save Connection**; if the same database is already open, that tab is shown instead.
Links and passwords are never written to logs.

| `oneclient://open` parameter | Meaning |
|---|---|
| `url` | Percent-encoded `postgresql://`, `postgres://`, `mysql://` or `mariadb://` URL (required). User, password and database are percent-decoded; `sslmode` is read and other parameters are ignored. |
| `name` | Tab name (optional). |
| `ssh` | `user@host[:port]`: connect through this SSH server. The database host in `url` is then as seen from it. |
| `jump` | `user@host[:port]`, repeatable or comma-separated: jump hosts before `ssh`, first hop first. |
| `ssh_agent` | `1password` for 1Password's SSH agent, or the path of an agent socket. Default: `SSH_AUTH_SOCK`. |
| `ssh_key` | Path of a private key to use instead of the agent. |

## Privacy and security

1Client sends no telemetry and connects only to the servers you configure. Everything it stores is in
`~/Library/Application Support/app.oneclient.desktop/`:

| File | Contents |
|---|---|
| `connections.json` | Saved connections, without passwords |
| `environments.json` | Your environment tags |
| `saved_queries.json`, `history.json` | Saved queries, and the queries you ran (the latest 500 per connection) |
| `diagrams/` | Diagram canvases, one file per connection: layout, notes and hidden items, no table data |
| `vault.json`, `vault.key` | Passwords and key passphrases, encrypted with ChaCha20-Poly1305; readable only by your user |
| `cli.sock` | Where the `1client` command reaches the running app; only your user can open it |

The vault keeps passwords out of plain-text files and backups, but its key lives next to it, so
software running as you could read it. For stronger protection, paste a 1Password reference
(`op://vault/item/field`) instead of a password: only the reference is stored, and the
[1Password CLI](https://developer.1password.com/docs/cli/) reads the secret when you connect.

*Read-only session* and *Ask before running writes* protect against mistakes; use database roles when
access has to be enforced. Details are in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#security-model).
To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Development

```sh
npm install
npm run tauri dev   # the app, with hot reload
npm run dev         # only the UI, in a browser, against a made-up backend (src/mock.ts)
npm run check       # TypeScript, predictor, sorting, SQL, diagram and SQL layout checks
cargo test --workspace
```

Live tests run against real servers; see the top of [`crates/core/tests/live.rs`](crates/core/tests/live.rs)
and [CONTRIBUTING.md](CONTRIBUTING.md).

```
crates/core/   Rust core: connections, encrypted vault, SSH tunnels, PostgreSQL and MySQL drivers (no UI code)
src-tauri/     Tauri shell: app state, the commands the UI calls, the macOS menu bar, the 1client command
src/           React + TypeScript UI: components/, lib/ (SQL parsing, sorting, editing), styles/
docs/          Architecture, design guidelines and screenshots
```

Read [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how tunnels, sessions, results and editing work,
and [docs/DESIGN.md](docs/DESIGN.md) for the visual language.

## Roadmap

- Restore open tabs and query text on launch
- Cancel a running query, and a statement timeout setting
- Insert and delete rows; a structure view (columns, indexes, DDL)
- Export results as CSV, TSV, JSON or `INSERT` statements
- Import hosts from `~/.ssh/config`
- `EXPLAIN` view, query parameters
- Signed and notarized builds with automatic updates
- Redis and SQLite

## Contributing

Issues and pull requests are welcome. Please read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## License

1Client is released under the [MIT License](LICENSE).
