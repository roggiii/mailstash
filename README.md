# Mailstash

Ein Desktop-Programm (Rust, egui) zum Abarbeiten von Rechnungsmails aus Microsoft 365, Exchange
Online und privaten Microsoft-Konten: Aktionen an eine Mail setzen, den Zielordner wählen und die
Positionen der Rechnung in eine Inventarliste übernehmen.

- Ein gewählter Ordner oder eine Weiterleitung wird nur vorgemerkt. Erst „Jobs ausführen“ erledigt
  die Jobs.
- Eine KI kann das Programm über MCP bedienen (Einstellungen → Agenten-Einstellungen, anfangs aus):
  Sie liest und zeigt Mails, lässt sie blinken und bereitet Arbeit vor, kann die Jobs aber nicht
  ausführen. Der Server hört nur auf `127.0.0.1:47811` und verlangt den Schlüssel aus
  `mcp-token.txt`. Er kann alle Mailtexte lesen.
- Die geladenen Mails eines Postfachs werden unverschlüsselt in seinem Ordner unter `postfach/`
  aufbewahrt. So sind sie beim nächsten Start gleich da, und nur neue werden geholt.
- Es wird nie eine Mail gelöscht. Ein Postfach auf dem Server sendet eine Weiterleitung, wenn
  „Jobs ausführen“ bestätigt wird; gefragt wird bei jedem Lauf, denn Gesendetes lässt sich nicht
  zurückholen. Testmails und Dateien bekommen nur einen ungesendeten Entwurf in `ausgang/`.
- Eine Weiterleiten-Aktion hat Adresse, Betreff und eigenen Text. Ein leerer Betreff ergibt „WG: “
  und den Betreff der Mail; `{Betreff}` steht für diesen Betreff. Der Text steht über der
  weitergeleiteten Mail, die Aufbau und Anhänge behält.
- Jedes Postfach hat eigene Jobs, Aktionen, Inventarliste und Versionen. Angelegt und gewechselt
  werden sie unter „Postfächer“.
- Eine Ordnerwahl wird mit dem „×“ hinter dem Ordnernamen zurückgenommen oder mit einem zweiten
  Klick auf den Ordner.
- „Jobs ausführen“ legt die Inventarliste außerdem als neue Version in `inventar/` ab (ein PDF und
  die CSV-Zeilen als Textdatei). Der Reiter „Inventar“ speichert eine auf Wunsch und listet die
  früheren.
- Änderungen lassen sich rückgängig machen (Strg+Z) und wiederherstellen (Strg+Y), bis die Jobs
  ausgeführt werden; ein Lauf ist endgültig.
- Das installierte Programm legt Protokoll, Aktionen, Inventar und Einstellungen in
  `%APPDATA%\Mailstash` ab; ein Debug-Build in dem Ordner, in dem er gestartet wird.
- Debug-Builds haben ein Demo-Postfach: den Ordner `demo/` mit erfundenen Rechnungen.
  Einstellungen → Debug (nur in Debug-Builds) lädt es neu und kann ein Update simulieren. Eigene
  `.eml`-Dateien lassen sich hinzulegen.
- Echte Mails bleiben aus dem Repository. Alle Mails in `samples/` sind erfunden.

## Postfach verbinden

„Postfächer“ → „Neues Postfach“. Das Fenster zeigt die Schritte, um die App in Microsoft Entra zu
registrieren (Firmenkonto) oder für ein privates Konto. Die delegierten Rechte:

| Recht | Firma | Privat | Wofür |
|---|---|---|---|
| `User.Read`, `openid`, `profile`, `offline_access` | ja | ja | anmelden und angemeldet bleiben |
| `Mail.Read.Shared` | ja | – | lesen, auch ein freigegebenes Postfach |
| `Mail.ReadWrite.Shared` | ja | – | verschieben |
| `Mail.Read`, `Mail.ReadWrite` | – | ja | lesen und verschieben |
| `Mail.Send` | ja | ja | aus dem eigenen Postfach weiterleiten |
| `Mail.Send.Shared` | ja | – | aus einem freigegebenen Postfach weiterleiten |

Für ein freigegebenes Postfach braucht das Konto in Exchange außerdem „Full Access“ darauf und zum
Weiterleiten „Send as“. „Rechte testen“ zeigt, welche Rechte da sind; der Test liest nur und sendet
nichts.

## Zugriff für KI (MCP)

1. Im Programm Einstellungen → Agenten-Einstellungen öffnen und den MCP-Server einschalten.
2. Den Befehl dort kopieren („Verbindet Claude Code …“) und in einem Terminal ausführen:

   ```sh
   claude mcp add --transport http mailstash http://127.0.0.1:47811/mcp --header "Authorization: Bearer <key>"
   ```

Der Befehl enthält den Zugangsschlüssel: nicht ins Repository und nicht in Chats geben.

### Claude-App (startet Mailstash selbst)

Einstellungen → Agenten-Einstellungen → „Mit Claude-App verbinden“ trägt Mailstash in die
`claude_desktop_config.json` der Claude-App ein (die alte Datei bleibt als `.bak`). Die Claude-App
ganz beenden und neu starten. Von da an startet Claude Mailstash, sobald es ein Werkzeug benutzt:
Der Eintrag führt `mailstash --mcp` aus, eine Tür über stdio ohne Fenster, die `initialize` und
`tools/list` selbst beantwortet, das Programm mit eingeschaltetem MCP-Server startet (`--mcp-on`),
wenn niemand zuhört, und jede Nachricht mit dem Schlüssel an den lokalen Server weitergibt. Ist
Mailstash schon offen und MCP aus, sagt die Tür das, statt eine zweite Kopie zu öffnen.

Die Tür eines Debug-Builds arbeitet in `target/testlauf`, wie `scripts/start.ps1`, damit die
Testdateien auch aus der Claude-App nutzbar sind. Der Knopf trägt das Programm ein, in dem er
geklickt wird: zum Testen im Debug-Build klicken und zurück im installierten Programm. „Verbindung
entfernen“ nimmt den Eintrag wieder heraus. Nur eines der beiden kann gleichzeitig offen sein.

| Zweck | Werkzeuge |
|---|---|
| Lesen | `list_folders`, `list_mails`, `read_mail`, `read_pdf_page`, `list_actions`, `list_jobs`, `list_inventory`, `get_log` |
| Zeigen | `show_mail`, `open_pdf`, `blink`, `open_tab` |
| Vorbereiten | `set_action`, `set_folder`, `remove_move` |
| Inventar | `add_position`, `edit_position`, `strike_position` |
| Verlauf | `undo`, `redo` |

Was eine Änderung auslöst:

- Kein Werkzeug führt die Jobs aus. Ein gewählter Ordner oder eine Weiterleitung wartet auf
  „Jobs ausführen“, auch wenn eine verschobene Mail zurück soll.
- Eine Inventar-Aktion übernimmt die Positionen der Mail in die Liste; wird sie weggenommen,
  verschwinden sie.
- Wird eine Weiterleiten-Aktion weggenommen, wird ihr ungesendeter Entwurf gelöscht. Was ein
  Postfach auf dem Server gesendet hat, bleibt vermerkt und wird nicht noch einmal gesendet.
- Eine gelöschte Aktion, die noch an einer Mail hängt, lässt sich mit `set_action` und `on: false`
  wegnehmen.
- `undo` nimmt die neueste Änderung zurück, egal ob von der KI oder vom Menschen.
- Preise sind netto, in Cent. `index` zählt die Positionen einer Mail ab 0.
- Gescannte PDFs haben keinen Text: mit `read_pdf_page` ansehen, die Positionen mit `add_position`
  eintragen, dann `edit_position` für Rechnungsnummer und Datum.

## Aufbau

| Pfad | Inhalt |
|---|---|
| `crates/core` | Mailquellen, Rechnungen lesen, Jobs, Rückgängig, `Command` und `State`; weiß nichts von der Oberfläche. Unit-Tests liegen im Modul. |
| `crates/connect` | Verbindungen zu Mailservern, ein Modul je Art hinter dem Trait `Connector`. Bisher Microsoft 365 (Graph): Es testet die Rechte und liest die neuesten Mails eines Posteingangs; beim Ausführen der Jobs verschiebt es und leitet weiter, die einzigen Änderungen auf dem Server. |
| `crates/ui` | Die egui-Oberfläche; ihre Gestaltungsregeln stehen in `UI-design.md`. `MailstashApp::show` zeichnet in ein `Ui`, so laufen Tests ohne Fenster. |
| `crates/ui/tests/it` | Integrationstests mit `egui_kittest` (ein Test-Binary je Crate). |
| `crates/update` | Die Selbstaktualisierung (siehe unten). |
| `apps/mailstash` | Das Programm (`main.rs`). `--simulate_mails` startet es mit erfundenen Mails statt des Postfachs. |
| `xtask` | `cargo xtask ci` = `fmt --check`, `clippy -D warnings`, `test`; außerdem `keygen` und `update-payload`. |
| `Packager.toml` | Definition der Installer für `cargo packager`. |
| `.github/workflows` | `ci.yml` (Linux, Windows, macOS) und `release.yml` (Installer als Release-Entwurf). |

Regel, wie bei ArtCraft: Die Oberfläche ändert den Zustand nur über `Command`. So kann eine
Kommandozeile oder Automatisierung später alles, was ein Fenster kann.

## Entwicklung

Benötigt Rust (<https://rustup.rs>). Unter Linux außerdem
`libxkbcommon-dev libwayland-dev libx11-dev libxrandr-dev libxi-dev libgl1-mesa-dev libgtk-3-dev`.
Unter Windows die Visual Studio Build Tools mit dem C++-Workload.

```sh
cargo run -p mailstash        # Programm starten
cargo test --workspace        # Tests
cargo xtask ci                # alle Prüfungen, wie in der CI
scripts\check.cmd             # Windows: Format, Lint, Tests; kurze Ausgabe
scripts\start.cmd             # Windows: bauen und in target\testlauf starten (-Simulate, -NoBuild)
```

## Installer bauen

```sh
cargo install cargo-packager --locked
cargo build --release -p mailstash
cargo packager --release
```

Ergebnis in `dist/`: unter Windows `setup.exe` und `.msi`, unter macOS `.dmg`, unter Linux `.deb`
und `.AppImage`. Ein Release entsteht durch das Pushen eines Tags:
`git tag v0.1.2 && git push --tags`. `release.yml` baut die Plattformen aus seiner Matrix (vorerst
nur Windows) und legt einen Release-**Entwurf** an, den man selbst veröffentlicht. Der `identifier`
in `Packager.toml` ist `io.github.roggiii.mailstash`; nicht mehr ändern, sobald jemand das Programm
installiert hat.

## Automatische Updates (eigener Code, `crates/update`)

Beim Start (abschaltbar) prüft das Programm die GitHub-Releases, öffnet ein Fenster mit der neuen
Version, zeigt den Fortschritt beim Herunterladen und ersetzt sich nach einem Klick selbst.
Sicherheit:

- Nur HTTPS, zu `api.github.com`, `github.com/<repo>/releases/download/` und den Download-Servern von
  GitHub.
- Jedes Update-Paket muss mit **Ed25519** signiert sein (Dateiname und Inhalt). Der öffentliche
  Schlüssel ist ins Programm eingebaut. Falscher Schlüssel, geänderte Bytes oder ein umbenanntes
  altes Paket werden abgelehnt. Keine Downgrades, keine Vorabversionen, keine Entwürfe.
- Der Release-Workflow schlägt fehl, wenn der Signaturschlüssel fehlt: kein Release ohne Signatur.

Einmalige Einrichtung:

1. `UPDATE_REPO` in `crates/core/src/lib.rs` auf das eigene Repository setzen (`owner/name`).
2. `cargo xtask keygen <Datei außerhalb des Repos>` ausführen, den ausgegebenen öffentlichen
   Schlüssel in `UPDATE_PUBLIC_KEY` eintragen und den Inhalt der Datei als GitHub-Secret
   `MAILSTASH_UPDATE_KEY` speichern. Der private Schlüssel gehört nie ins Repository.
3. Tag pushen, den Entwurf prüfen, veröffentlichen. Angeboten werden nur veröffentlichte Releases.

Solange Repository oder Schlüssel nicht gesetzt sind, bleiben Updates aus, und das Programm sagt das.

## Signieren für das Betriebssystem (Zertifikate)

- **Windows:** die Secrets `WINDOWS_CERT_PFX_BASE64` und `WINDOWS_CERT_PASSWORD` setzen;
  `release.yml` signiert dann die EXE vor dem Verpacken. Ohne sie gibt der Lauf eine Warnung aus,
  und SmartScreen warnt bei der Installation.
- **macOS:** Developer-ID-Signatur und Notarisierung sind noch nicht eingebaut. Das Update muss dort
  eine vollständige signierte `.app` liefern, weil das Ersetzen der Programmdatei allein die
  Signatur des Bundles bricht. Bis dahin ist der Update-Weg unter macOS ungetestet.

## Noch offen

Installer für Linux und macOS (ihre Konfiguration für `cargo packager` ist ungetestet, die Jobs sind
in `release.yml` abgeschaltet), Code-Signing-Zertifikate und die Notarisierung unter macOS.
