# Fragen zur Spezifikation

# Offen

Jeder Punkt nennt die offene Stelle in `DESIGN.md`, die umgesetzte Lesart und,
wo er davon abweicht, meinen Vorschlag.

## F. Aus Phase 4

**F1. Was akzeptiert `--commit`?** (12.2)
Die Spezifikation nennt `<hash>`.
*Umgesetzt:* nur Hashes, auch abgekürzt und in Großschreibung. `HEAD` oder
Branch-Namen werden abgelehnt, dafür gibt es `$(git rev-parse HEAD)` und
`--branch`. Sieht ein Branch wie der abgekürzte Hash aus, wird ebenfalls
abgelehnt, dann hilft ein längerer Hash.
*Vorschlag:* Zusätzlich genau `HEAD` erlauben, weil "der Commit, den ich gerade
gemacht habe" der häufigste Fall ist. Gespeichert wird ohnehin der volle Hash.

**F2. Branches von Remotes.** (8.4)
*Umgesetzt:* `--branch feature` meint nur den lokalen Branch, sonst muss der
Remote dabeistehen (`origin/feature`). Es wird nie automatisch ein Fetch
ausgeführt.

**F3. `repo path` auf ein Verzeichnis ohne git-Repo.** (12.2)
*Umgesetzt:* Fehler `REPO_UNAVAILABLE` (Exit 6), der Pfad wird nicht gespeichert.
Ein Unterverzeichnis eines git-Repos ist erlaubt.

**F4. `has_release` in unvollständigen Klonen.** (9.3)
In einem Shallow Clone fehlt git ein Teil der Historie. `merge-base` kann dann
"nicht enthalten" melden, obwohl das Release den Commit enthält.
*Umgesetzt:* keine Sonderbehandlung, der Guard bleibt dann zu.
*Vorschlag:* In Phase 6 in der README erwähnen.

**F5. Bestätigen eines Kopfes, der selbst eine Auflösung war.** (9.2, E1)
Bei Auflösungs-Events ist `from` rein informativ. Wurde der Kopf über die Regel
eines anderen Kopfes erreicht, gibt es `from -> to` womöglich nicht im Workflow.
*Umgesetzt:* wörtlich nach E1, dann ist `--force` nötig. Das betrifft nur zwei
Verzweigungen kurz hintereinander.

# Entschieden

**Alle Punkte A bis E sind seit dem 24.12.2026 entschieden** und stehen im
Entscheidungsprotokoll von `DESIGN.md` (17). Steht bei einem Punkt keine
Entscheidung, wurde er wie vorgeschlagen übernommen. Die Texte beschreiben den
Stand davor.

## A. Verhalten

**A1. Gehört die Auswertung von `tests_pass` zu Phase 2 oder 5?** (15)
Phase 2 nennt "Guards (ohne Testausführung)", Phase 5 nennt ausdrücklich "Guard
`tests_pass` nach 9.4".
*Umgesetzt:* Phase 5. Bis dahin ist der Guard für Tasks ohne Tests erfüllt und
für Tasks mit Tests immer gesperrt. `--force` funktioniert. Auch der Teststatus
in `projection/` folgt erst in Phase 5.

**A2. Eine Verzweigung umgeht alle Guards.** (9.2)
Ein Auflösungs-Event wird "nur auf einen gültigen Zielzustand geprüft". Damit
kann ein Task mit zwei Köpfen ohne grüne Tests und ohne `--force` nach `done`
wechseln, und das Event enthält keine `evidence`.
*Umgesetzt:* wörtlich so.
*Vorschlag:* Spezifikation ändern. Gibt es vom Zustand mindestens eines Kopfes
eine Regel zum Ziel, gelten deren Guards. Sonst ist `--force` nötig.
*Entschieden:* Vorschlag übernommen. Der vorläufige Kopf wird zuerst geprüft,
dann die übrigen. `* -> cancelled` passt immer.

**A3. Story mit offenen und abgebrochenen Tasks.** (9.5)
Ein Task `todo`, einer abgebrochen: Nach dem Wortlaut greift "sonst → in
Arbeit", obwohl niemand daran arbeitet.
*Umgesetzt:* wörtlich, also "in Arbeit".
*Vorschlag:* Abgebrochene Tasks ignorieren, solange es andere gibt. Dann wäre
die Story "offen".
*Entschieden:* Vorschlag übernommen.

**A4. Darf `--force` auch Übergänge erzwingen, die der Workflow nicht kennt?** (9.3)
*Umgesetzt:* Nein. "Ignoriert Guards" heißt nur Guards. Der Übergang muss im
Workflow stehen.
*Entschieden:* wie umgesetzt. Ausnahme: Ist der aktuelle Zustand im Workflow nicht
definiert, darf `--force` jeden definierten Zielzustand setzen.

**A5. Unlesbare Event-Datei eines Tasks.** (7)
Aus den übrigen Events ließe sich ein falscher Status ableiten.
*Umgesetzt:* Das übrige Repo bleibt nutzbar. Der Status dieses Tasks ist
unbekannt, `move` wird auch mit `--force` abgelehnt, und seine Story gilt
höchstens als "in Arbeit". Ist `task.json` selbst unlesbar, ist die Story nicht
bekannt. Der Task fehlt dann in deren Status und erscheint nur als Problem.

**A6. Sprache der Meldungen.**
Die Spezifikation ist deutsch und zitiert deutsche Meldungen, das Projekt soll
Open Source werden.
*Umgesetzt:* Code, Kommentare und Meldungen auf Englisch.

## B. Kleinere Festlegungen in Phase 1

**B1. PM-Repo-Suche.** (6) Ein Pfad aus `--pm` oder `MILEPOST_PM` muss das
Wurzelverzeichnis selbst sein. Fehlt dort der Marker, ist das ein Fehler ohne
Rückfall auf den nächsten Schritt. Eine leere Variable gilt als nicht gesetzt.

**B2. Pflichtfelder.** (8) Optional beim Lesen sind `description`, `depends_on`,
`contracts`, `tests`, `guards`, `story.milestone` und alle Felder in
`local.json` außer `schema`. Alle anderen Felder sind Pflicht, auch
`task.type`: Der Standard `code` gilt nur beim Anlegen.

**B3. Fehlende Dateien.** (7, 8.1) Ein fehlendes `repos.json` bedeutet "keine
Repos registriert", weil `init` die Datei nicht anlegt. Fehlende
Unterverzeichnisse gelten als leer, weil git leere Verzeichnisse nicht speichert.

**B4. IDs.** (7) Gültig ist nur die kanonische Schreibweise (UUIDv7, klein, mit
Bindestrichen). Sie muss dem Datei- bzw. Verzeichnisnamen entsprechen. Präfixe
haben keine Mindestlänge, Großschreibung und Bindestriche sind dort egal.
*Vorschlag für Phase 3:* Befehle für einen Typ suchen nur in diesem Typ, `show`
sucht in Tasks, Stories und Meilensteinen, aber nicht in Events.

**B5. Namen von Workflow-Typen.** (8.3) `type` wird zum Dateinamen, deshalb sind
nur `A-Z a-z 0-9 . _ -` erlaubt, beginnend mit Buchstabe oder Ziffer. Der `type`
im Workflow muss dem Dateinamen entsprechen.

**B6. Contract-Pfade.** (8.3) Kein Teil des Pfads unterhalb des PM-Repos darf ein
Symlink sein, nicht nur die Datei selbst. Leere und `.`-Bestandteile sind
ungültig. Die Endung `.schema.json` aus Abschnitt 5 wird nicht erzwungen.
Existenz und Symlinks werden erst bei der Verwendung geprüft, nicht beim Laden.

**B7. Unbekannter Event-Typ oder unbekannter `kind`.** (7) "Unbekannte Felder
ignorieren" gilt nicht für unbekannte Werte. Solche Events sind ungültig (Folge:
A5). Neue Event-Typen brauchen damit eine höhere `schema`-Version.

**B8. `test_run`.** (8.4) `duration` wird als ganze Sekunden gelesen, die Einheit
fehlt in der Spezifikation. `exit_code` ist außer bei `error` optional, weil ein
Prozess bei Timeout oder Signal keinen hat.

**B9. "Mehr als ein Initialzustand".** (9.1) `initial` ist ein einzelner Text,
der Fall kann also kaum auftreten. Eine Liste oder ein doppelter Schlüssel
`initial` wird abgelehnt.

**B10. Fremde Dateien im PM-Repo.** Versteckte Einträge, `*.tmp` und in `events/`
und `workflows/` alles ohne Endung `.json` werden ignoriert. Verzeichnisse und
Event-Dateien ohne gültige UUID im Namen werden als Problem gemeldet.

**B11. Schreiben.** (7) Auch bei normalen Dateien wird nach dem `rename` das
Verzeichnis synchronisiert, was die Spezifikation nur für Events nennt. Der
Rückfall auf `create_new` greift bei jedem `hard_link`-Fehler außer "existiert
bereits", weil Dateisysteme fehlende Hardlinks unterschiedlich melden. Beides
kann nichts überschreiben.

## C. Kleinere Festlegungen in Phase 2

**C1. `*` in Übergängen.** (9.1) `*` gilt für alle Zustände außer dem Ziel selbst
(`cancelled → cancelled` ist kein Übergang), auch für Zustände, die der Workflow
nicht mehr kennt. Eine Regel mit konkretem `from` hat Vorrang vor `*`. Ein
Zustand darf nicht `*` heißen.

**C2. Initialzustand mit `final`.** (9.1) Die Kategorie ist `todo`, weil diese
Regel zuerst steht. `deps_done` prüft dagegen wörtlich `final: "success"`.

**C3. Kette ohne Kopf.** (9.2) Bilden alle Transitions einen Zyklus, gibt es
keinen Kopf und damit keinen definierten Status. Dann vertritt das neueste Event
nach `(at, id)` den Kopf, und das nächste `move` führt aus dem Zyklus heraus.

**C4. Vorgänger im Konflikt.** (9.3) `deps_done` verwendet den vorläufigen Status.
Nicht existierende Vorgänger gelten als nicht erfüllt.

**C5. Status außerhalb des Workflows.** (9.5) Ein Task mit fehlendem Workflow oder
undefiniertem Status hat keine Kategorie. Für die Story zählt er als "sonst",
also "in Arbeit".

**C6. `has_release`.** (9.3) Ein passendes Release genügt, auch wenn andere
Releases nicht prüfbar sind. Ist keines passend und mindestens eines nicht
prüfbar, wird das als Grund gemeldet.

**C7. Aufbau der Crate.** (13) Bisher gibt es nur eine Bibliothek. `main.rs` kommt
in Phase 3 dazu, die CLI nutzt dann dieselbe Bibliothek.

## D. Für die nächsten Phasen

**D1. Woher kommen die Workflows nach `init`?** (5, 9.1, 18; Phase 3)
`init` legt nur `milepost.json` und `.gitignore` an, Vorlagen sind nach dem MVP
vorgesehen. Direkt nach `init` lässt sich also kein Task bewegen.
*Vorschlag:* `code`, `test` und `doc` schon in Phase 3 bei `init` anlegen.

**D2. Unbekannte Felder beim Zurückschreiben.** (7; Phase 3)
`repo add` und `repo path` ändern bestehende Dateien. Über die Modelle
geschrieben gingen unbekannte Felder verloren.
*Vorschlag:* In diesen Fällen das JSON-Dokument selbst ändern.

**D3. Format von `contracts_hash`.** (8.4; Phase 5)
Pfad und Bytes ohne Trennung aneinanderzuhängen ist nicht eindeutig.
*Vorschlag:* Vor Pfad und Inhalt jeweils die Länge als 8 Byte (Big Endian)
schreiben. Doppelte Pfade zählen einmal.

**D4. `test_run` ohne aktuellen Commit.** (8.4, 10.1; Phase 5)
`commit` ist ein Pflichtfeld, ohne Link gibt es aber keinen Wert.
*Vorschlag:* `task test` bricht mit Fehler ab und schreibt kein Event.

## E. Aus Phase 3

**E1. Einen der Köpfe bestätigen braucht `--force`.** (9.2)
Folge von A2: Im Beispiel aus 9.2 (`in_progress` und `cancelled`) führt von
keinem Kopf eine Regel nach `in_progress`. Wer genau diesen Stand behalten will,
braucht `--force`. Dasselbe gilt, wenn zwei Personen gleichzeitig
`open -> in_progress` ausgeführt haben, was der häufigste Fall sein dürfte.
*Umgesetzt:* wörtlich, also mit `--force`.
*Vorschlag:* Ist das Ziel der Zustand eines Kopfes, gelten die Guards der Regel,
über die dieser Kopf erreicht wurde (`from -> to` seines Events).
*Entschieden:* Vorschlag übernommen. Regeln von einem Kopf zum Ziel haben Vorrang.

**E2. Kein Weg zurück aus `done`.** (9.1)
Endzustände dürfen ausgehende Übergänge haben (Reopen), die Standard-Workflows
enthalten aber keinen. Wer einen Task wieder öffnen will, muss den Workflow
ändern, denn auch `--force` hilft nach A4 nicht.
*Umgesetzt:* `code` wörtlich aus 9.1, `test` und `doc` ebenso ohne Reopen.
*Vorschlag:* In allen drei Workflows `done -> in_progress` ergänzen, dazu
`cancelled -> open`.
*Entschieden:* Vorschlag übernommen, ohne Guards und ohne `released -> in_progress`.

**E3. `test` und `doc` ohne `deps_done`.** (9.1)
Für beide ist nur `has_commit` genannt. Damit wird `depends_on` bei diesen Typen
nie geprüft.
*Umgesetzt:* wörtlich, `has_commit` steht auf `in_progress -> done`. Dazu kommt
`* -> cancelled` wie bei `code`.
*Vorschlag:* `deps_done` auf `open -> in_progress` ergänzen.
*Entschieden:* Vorschlag übernommen.

**E4. Wo und wie arbeitet `init`?** (5, 6)
*Umgesetzt:* `init` arbeitet in `--pm` oder im aktuellen Verzeichnis und
ignoriert `MILEPOST_PM`, damit es nicht unbemerkt woanders etwas anlegt. Name ist
der Verzeichnisname. Vorhandene Workflow-Dateien bleiben, in `.gitignore` werden
nur fehlende Zeilen ergänzt. `git init` wird nicht ausgeführt.
*Entschieden:* wie umgesetzt, dazu ein Hinweis, wenn das Verzeichnis kein git-Repo ist.

**E5. Kein Akteur ermittelbar.** (8.2)
*Umgesetzt:* Fehler `ACTOR_UNKNOWN` mit Hinweis, statt ein Event ohne
brauchbaren Namen zu schreiben.

**E6. Was prüft `task new`?** (12.2)
*Umgesetzt:* Story, Vorgänger, Repo-Alias und Workflow müssen existieren. Ein
noch fehlender Contract ist nur eine Warnung, weil der erste Task einer Story ihn
oft erst anlegt. Ein `timeout` pro Test lässt sich nur in `task.json` setzen.
*Entschieden:* wie umgesetzt. Phase 5 ergänzt `--test <id>[:<sekunden>]=<cmd>`.

**E7. `repo add` und `repo path`.** (12.2)
*Umgesetzt:* `repo add` lehnt einen vorhandenen Alias ab, `repo path` ersetzt den
bisherigen Pfad. Das Verzeichnis muss existieren und wird absolut gespeichert.
Ob es ein git-Repo ist, wird noch nicht geprüft (Phase 4).

**E8. Weitere Fehlercodes und Exit-Codes.** (12.3)
Die Spezifikation nennt nur Beispiele. *Umgesetzt* und in `docs/cli.md`
festgeschrieben: zusätzlich `USAGE`, `INVALID_ARGUMENT`, `ACTOR_UNKNOWN` (Exit 2),
`IO_ERROR`, `ALREADY_INITIALIZED`, `ALREADY_EXISTS`, `WORKFLOW_UNAVAILABLE`
(Exit 1). `PM_NOT_FOUND` hat Exit 3, `SCHEMA_ERROR` Exit 1. Da dies ein stabiler
Vertrag ist, bitte einmal durchsehen.
*Entschieden:* freigegeben. Bis 1.0 dürfen Codes hinzukommen, bestehende ändern
sich nicht.

**E9. Ausgabe von `list` und Statusnamen.** (9.5, 12.2)
*Umgesetzt:* `list` ohne Angabe zeigt Tasks. Stories und Meilensteine haben
`status` mit `open`, `in_progress`, `done`, `cancelled`. Tasks haben `state` aus
dem Workflow und `category` mit `todo`, `active`, `success`, `cancelled`.
*Entschieden:* einheitlich `todo`, `active`, `done`, `cancelled` für alle drei.
`state` und `"final": "success"` bleiben.
