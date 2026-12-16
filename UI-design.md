# UI-Design

Regeln für die Oberfläche (`crates/ui`). Wer etwas Neues baut, hält sich daran; wer eine Regel
ändert, ändert sie auch hier.

## Sprache

- Die Oberfläche ist deutsch. Die Update-Texte im Menü „Einstellungen“ sind noch englisch.

## Menüs

- Alle Menüs der Menüleiste **und ihre Untermenüs** sind gleich breit: `MENU_WIDTH` (380).
  Jedes `menu_button` beginnt mit `ui.set_width(MENU_WIDTH);`, auch ein Untermenü, denn es
  übernimmt die Breite nicht von selbst.
- Ein Eintrag, der etwas auslöst, schließt das Menü (`ui.close()`).
- Ein Bereich, dessen Inhalt wechselt, bekommt eine feste Höhe, damit das Menü nicht springt
  (`UPDATES_HEIGHT`).

## Farben und Formen

- Blau `OUTLOOK_BLUE` für Auswahl, Links und den Hauptbutton; weiße Schrift darauf.
- Ecken mit Radius 4, Button-Innenabstand 10 × 4, Abstand zwischen Elementen 8 × 5
  (`style.rs`).
- Hell und Dunkel müssen beide funktionieren: Farben aus `ui.visuals()` nehmen, wo es geht.

## Fenster

- Fragen und Dialoge sind `egui::Modal`. Esc und ein Klick daneben brechen ab.
- Ein Fenster, das von selbst aufgeht (Update), legt sich nicht über eine offene Frage.
- Buttons stehen unten rechts: Hauptbutton links von den anderen, „Später“ bzw. Abbrechen ganz
  rechts.

## Fortschritt

- Schmaler eckiger Balken (4 hoch), darüber links was passiert („Lädt 7,2 MB von 11,7 MB“),
  rechts die Prozent. Ist die Größe unbekannt, läuft ein Stück über den Balken.

## Debug

- Ein Debug-Build zeigt oben rechts groß „DEBUG“. Ein Schild für Test oder Produktiv gibt es nicht.
- Alles zum Ausprobieren (Demo-Postfach laden, Update simulieren) steht unter
  „Einstellungen → Debug“ in `debug_menu.rs`. Das Modul gibt es nur im Debug-Build
  (`#[cfg(debug_assertions)]`).
