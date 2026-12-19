//! How the app is registered in Entra, for company and for private accounts.

use crate::{Block, Help, Section};

use Block::{Path, Points, Table, Warning};

const ENTRA: &str = "https://entra.microsoft.com";
const NAMES: &str = "Die Namen stehen so, wie das englische Portal sie zeigt.";

pub(super) const HELP: Help = Help {
    url: ENTRA,
    intro: "Für Firmenkonten mit Microsoft 365.",
    note: NAMES,
    sections: &[
        Section {
            title: "1. App registrieren (einmalig)",
            blocks: &[
                Path("entra.microsoft.com › App registrations › New registration"),
                Table {
                    head: ["Feld", "Eintragen"],
                    rows: &[
                        ["Name", "Mailstash"],
                        [
                            "Supported account types",
                            "Accounts in this organizational directory only (Single tenant)",
                        ],
                        ["Redirect URI: Plattform", "Public client/native (mobile & desktop)"],
                        ["Redirect URI: Adresse", "http://localhost"],
                    ],
                },
                Points(&["Zum Schluss „Register“."]),
            ],
        },
        Section {
            title: "2. Redirect URI prüfen oder nachtragen",
            blocks: &[
                Path("App › Authentication › Add a platform › Mobile and desktop applications"),
                Points(&["Custom redirect URIs: http://localhost (http, ohne Port, ohne Schrägstrich am Ende)"]),
                Warning("Nicht die Plattform „Web“ verwenden. Kein Client secret anlegen."),
            ],
        },
        Section {
            title: "3. Die beiden IDs",
            blocks: &[
                Path("App › Overview"),
                Table {
                    head: ["In Entra", "Feld in Mailstash"],
                    rows: &[
                        ["Application (client) ID", "Anwendungs-ID (Client)"],
                        ["Directory (tenant) ID", "Verzeichnis-ID (Mandant)"],
                    ],
                },
            ],
        },
        Section {
            title: "4. Rechte vergeben",
            blocks: &[
                Path("App › API permissions › Add a permission › Microsoft Graph › Delegated permissions"),
                Table {
                    head: ["Anhaken", "Wofür"],
                    rows: &[
                        ["User.Read", "Anmelden"],
                        ["openid", "Wer sich anmeldet (unter „OpenId permissions“)"],
                        ["profile", "Name lesen (unter „OpenId permissions“)"],
                        ["offline_access", "Angemeldet bleiben (unter „OpenId permissions“)"],
                        ["Mail.Read.Shared", "Mails lesen"],
                        ["Mail.ReadWrite.Shared", "Mails verschieben"],
                        ["Mail.Send", "Weiterleitungen senden"],
                        ["Mail.Send.Shared", "Aus dem freigegebenen Postfach senden"],
                    ],
                },
                Warning("Delegated, nicht Application permissions."),
            ],
        },
        Section {
            title: "5. Administratorzustimmung",
            blocks: &[
                Points(&[
                    "Nur nötig, wenn beim Anmelden „Need admin approval“ erscheint. Ein Administrator gibt frei:",
                ]),
                Path("App registrations › All applications › Mailstash › API permissions › Grant admin consent"),
                Points(&[
                    "Eine Nachricht bekommt er nur, wenn der „Admin consent workflow“ eingeschaltet ist. Die Anfrage steht dann unter Enterprise applications › Admin consent requests. Sonst selbst Bescheid geben.",
                ]),
            ],
        },
        Section {
            title: "6. Zugriff auf das freigegebene Postfach",
            blocks: &[
                Path("Exchange admin center › Recipients › Mailboxes › Postfach › Delegation"),
                Points(&[
                    "Bei „Read and manage (Full Access)“ das eigene Konto eintragen. Kann bis zu einer Stunde dauern.",
                    "Zum Senden aus dem freigegebenen Postfach dort auch „Send as“ eintragen.",
                    "Das Postfach braucht Exchange Online.",
                ]),
            ],
        },
        Section {
            title: "7. Testen",
            blocks: &[Points(&[
                "Felder ausfüllen, „Rechte testen“, im Browser anmelden.",
                "„Postfach öffnen“ holt die Ordner und die neuesten 50 Mails. Verschoben und gesendet wird erst bei „Jobs ausführen“.",
            ])],
        },
        Section {
            title: "Häufige Fehler",
            blocks: &[Table {
                head: ["Meldung", "Was tun"],
                rows: &[
                    [
                        "AADSTS500113, AADSTS50011",
                        "Redirect URI fehlt oder ist falsch (Schritt 2)",
                    ],
                    ["AADSTS7000218", "Die Redirect URI steht unter „Web“ (Schritt 2)"],
                    [
                        "AADSTS700016, AADSTS90002",
                        "Anwendungs-ID oder Verzeichnis-ID stimmt nicht (Schritt 3)",
                    ],
                    ["AADSTS65001", "Zustimmung fehlt (Schritt 5)"],
                    ["Fehler nur im Browser", "Hier „Abbrechen“ klicken und neu testen"],
                    [
                        "Postfach nicht erreichbar",
                        "Adresse und Vollzugriff prüfen (Schritt 6)",
                    ],
                ],
            }],
        },
    ],
};

pub(super) const PRIVATE_HELP: Help = Help {
    url: ENTRA,
    intro: "Für private Konten wie outlook.com oder hotmail. Rechte musst du nirgends eintragen: Microsoft fragt bei der ersten Anmeldung, ob Mailstash sie bekommen darf.",
    note: NAMES,
    sections: &[
        Section {
            title: "1. App registrieren (einmalig)",
            blocks: &[
                Path("entra.microsoft.com › App registrations › New registration"),
                Table {
                    head: ["Feld", "Eintragen"],
                    rows: &[
                        ["Name", "Mailstash"],
                        [
                            "Supported account types",
                            "Any Entra ID tenant + Personal Microsoft accounts",
                        ],
                        ["Redirect URI: Plattform", "Public client/native (mobile & desktop)"],
                        ["Redirect URI: Adresse", "http://localhost"],
                    ],
                },
                Points(&[
                    "Zum Schluss „Register“.",
                    "Gibt es die App schon: App › Authentication › Supported account types umstellen und speichern.",
                ]),
            ],
        },
        Section {
            title: "2. Die Anwendungs-ID",
            blocks: &[
                Path("App › Overview"),
                Points(&["„Application (client) ID“ in das Feld kopieren. Eine Verzeichnis-ID wird nicht gebraucht."]),
            ],
        },
        Section {
            title: "3. Anmelden",
            blocks: &[Points(&[
                "„Rechte testen“, im Browser das gewünschte Konto wählen und zustimmen.",
                "„Postfach öffnen“ holt die Ordner und die neuesten 50 Mails. Dabei fragt Microsoft zusätzlich nach den Rechten zum Verschieben und Senden. Beides geschieht erst bei „Jobs ausführen“.",
            ])],
        },
        Section {
            title: "Häufige Fehler",
            blocks: &[Table {
                head: ["Meldung", "Was tun"],
                rows: &[
                    ["AADSTS500113, AADSTS50011", "Die Redirect URI http://localhost fehlt"],
                    [
                        "AADSTS7000218",
                        "Redirect URI steht unter „Web“ statt „Mobile and desktop applications“",
                    ],
                    [
                        "AADSTS700016, unauthorized_client",
                        "Anwendungs-ID falsch oder App nicht für private Konten freigegeben (Schritt 1)",
                    ],
                    [
                        "Fehler zum Manifest",
                        "Unter Manifest „requestedAccessTokenVersion“ auf 2 setzen",
                    ],
                    ["Fehler nur im Browser", "Hier „Abbrechen“ klicken und neu testen"],
                ],
            }],
        },
    ],
};
