# Mailstash

A desktop tool (Rust, egui) for working through invoice mails: set actions on a mail, choose the
folder it goes to, and read the positions of its invoice onto an inventory list.

- Choosing a folder or a forward only plans a job. "Jobs ausführen" does the jobs.
- An AI can use the program over MCP (Einstellungen → Agenten-Einstellungen, off by default): it reads and
  shows mails, lets them blink and prepares work, but cannot run the jobs. The server listens on
  `127.0.0.1:47811` only and asks for the key in `mcp-token.txt`. It can read all mail text.
- The loaded mails of a server mailbox are kept, not encrypted, in its folder under `postfach/`,
  so that they are there at the next start and only new ones are fetched.
- No mail is ever deleted. A server mailbox sends a forward when "Jobs ausführen" is confirmed
  (it needs `Mail.Send`); test mails and files only get an unsent draft in `ausgang/`.
- "Jobs ausführen" also keeps the inventory list as a new version in `inventar/` (a PDF and the
  CSV lines as a text file); the Inventar tab saves one on demand and lists the earlier ones.
- Changes can be undone (Strg+Z) and redone (Strg+Y) until the jobs are run; a run is final.
- The mailbox is not connected yet: the only mails are those of the demo mailbox in debug builds.
- The installed program keeps its log, tags, inventory and settings in `%APPDATA%\Mailstash`; a
  debug build uses the folder it is started in.
- Debug builds have a demo mailbox: the folder `demo/`, created with the invented invoices. Einstellungen → Debug
  (only there in debug builds) loads it again and can simulate an update. Own
  `.eml` files can be added to it.
- Real mail stays out of the repository. All mails in `samples/` are invented.

## AI access (MCP)

1. In the app, open Einstellungen → Agenten-Einstellungen and switch on MCP-Server.
2. Copy the connect command there ("Verbindet Claude Code …") and run it in a terminal:

   ```sh
   claude mcp add --transport http mailstash http://127.0.0.1:47811/mcp --header "Authorization: Bearer <key>"
   ```

The command holds the access key: keep it out of the repository and out of chats.

### Claude app (starts Mailstash by itself)

Einstellungen → Agenten-Einstellungen → "Mit Claude-App verbinden" adds Mailstash to the Claude app's
`claude_desktop_config.json` (the old file is kept as `.bak`). Quit the Claude app completely and
start it again. From then on Claude starts Mailstash when it uses a tool: the entry runs
`mailstash --mcp`, a window-less stdio door that answers `initialize` and `tools/list` itself,
starts the program with the MCP server on (`--mcp-on`) when nothing listens, and passes every
message on to the local server with its key. If Mailstash is already open with the MCP switch off,
the door says so instead of opening a second copy.

A debug build's door works in `target/testlauf`, like `scripts/start.ps1`, so the test files can be
used from the Claude app too. The button enters the program it is clicked in: click it in the debug
build to test, and in the installed program to go back. "Verbindung entfernen" takes the entry out again. Only one of the two can be open at a time.

| Purpose | Tools |
|---|---|
| Read | `list_folders`, `list_mails`, `read_mail`, `read_pdf_page`, `list_actions`, `list_jobs`, `list_inventory`, `get_log` |
| Show | `show_mail`, `open_pdf`, `blink`, `open_tab` |
| Prepare | `set_action`, `set_folder`, `remove_move` |
| Inventory | `add_position`, `edit_position`, `strike_position` |
| History | `undo`, `redo` |

What a change sets off:

- There is no tool that runs the jobs. A chosen folder or forward waits for "Jobs ausführen", also
  when a moved mail is to go back.
- Setting an inventory action reads the mail's positions onto the list; taking it off removes them.
- Taking off a forwarding action deletes its draft if one was written and is not sent.
- A deleted action that is still on a mail can be taken off with `set_action` and `on: false`.
- `undo` takes back the newest change, whether the AI or the person made it.
- Prices are net, in cents. `index` counts the positions of one mail from 0.
- Scanned PDFs have no text: look at them with `read_pdf_page` and enter the positions with
  `add_position`, then `edit_position` for invoice number and date.

## Layout

| Path | Contents |
|---|---|
| `crates/core` | Mail sources, invoice reading, jobs, undo, `Command` and `State`; knows nothing about the UI. Unit tests live in the module. |
| `crates/connect` | Connections to mail servers, one module per kind behind the `Connector` trait. So far Microsoft 365 (Graph), it tests the rights and reads the newest mails of an inbox; the only change on the server is moving a mail when the jobs are run. |
| `crates/ui` | The egui interface; its design rules are in `UI-design.md`. `MailstashApp::show` draws into a `Ui`, so tests run without a window. |
| `crates/ui/tests/it` | Integration tests with `egui_kittest` (one test binary per crate). |
| `crates/update` | The self-updater (see below). |
| `apps/mailstash` | The executable app (`main.rs`). `--simulate_mails` starts it on invented mails instead of the mailbox. |
| `xtask` | `cargo xtask ci` = `fmt --check`, `clippy -D warnings`, `test`; also `keygen` and `update-payload`. |
| `Packager.toml` | Installer definition for `cargo packager`. |
| `.github/workflows` | `ci.yml` (Linux, Windows, macOS) and `release.yml` (installers as a draft release). |

Rule, as in ArtCraft: the UI changes state only through `Command`. That way a CLI or automation can
later do everything a window can.

## Development

Requires Rust (<https://rustup.rs>). On Linux you also need
`libxkbcommon-dev libwayland-dev libx11-dev libxrandr-dev libxi-dev libgl1-mesa-dev libgtk-3-dev`.
On Windows you need the Visual Studio Build Tools with the C++ workload.

```sh
cargo run -p mailstash        # start the app
cargo test --workspace        # tests
cargo xtask ci                # all checks, same as CI
scripts\check.cmd             # Windows: format, lint, test; short output
scripts\start.cmd             # Windows: build and start in target\testlauf (-Simulate, -NoBuild)
```

## Building installers

```sh
cargo install cargo-packager --locked
cargo build --release -p mailstash
cargo packager --release
```

Output in `dist/`: Windows `setup.exe` and `.msi`, macOS `.dmg`, Linux `.deb` and `.AppImage`.
A release is created by pushing a tag: `git tag v0.1.2 && git push --tags`. `release.yml` builds
the platforms listed in its matrix (Windows only for now) and creates a **draft** release that you
publish yourself. The `identifier` in `Packager.toml` is `io.github.roggiii.mailstash`; do not
change it once users have installed the app.

## Automatic updates (own code, `crates/update`)

On start (can be switched off) the app checks the GitHub releases, opens a window that offers the
new version, shows the download progress and replaces itself after one click. Security:

- HTTPS only, to `api.github.com`, `github.com/<repo>/releases/download/` and GitHub's download hosts.
- Every update package must be signed with **Ed25519** (file name and contents). The public key is
  built into the app. A wrong key, changed bytes or a renamed old package are rejected. No downgrades,
  no pre-releases, no drafts.
- The release workflow fails if the signing key is missing: no release without a signature.

One-time setup:

1. Set `UPDATE_REPO` in `crates/core/src/lib.rs` to your repository (`owner/name`).
2. Run `cargo xtask keygen <file outside the repo>`, put the printed public key into
   `UPDATE_PUBLIC_KEY`, and store the file's contents as the GitHub secret `MAILSTASH_UPDATE_KEY`.
   The private key never belongs in the repo.
3. Push a tag, check the draft, publish it. Only published releases are offered to users.

While the repo or key is not set, updates stay off and the app says so.

## Operating-system signing (certificates)

- **Windows:** set the secrets `WINDOWS_CERT_PFX_BASE64` and `WINDOWS_CERT_PASSWORD`; `release.yml`
  then signs the EXE before packaging. Without them the run prints a warning and SmartScreen warns
  users during installation.
- **macOS:** Developer ID signing and notarization are not built in yet. The update has to deliver a
  complete signed `.app` there, because replacing only the executable would break the bundle's
  signature. Until then the macOS update path is untested.

## Still open

Linux and macOS installers (their `cargo packager` configuration is untested and the jobs are
disabled in `release.yml`), OS code-signing certificates, and macOS notarization.
