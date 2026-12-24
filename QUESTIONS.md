# Fragen zur Spezifikation

# Offen

Jeder Punkt nennt die offene Stelle in `DESIGN.md`, die umgesetzte Lesart und,
wo er davon abweicht, meinen Vorschlag.

## H. Aus Phase 6

**H1. Was ist bei `verify` ein Fehler, was eine Warnung?** (11)
*Umgesetzt:* Was die Spezifikation "Warnung" nennt, ist eine Warnung, alles andere
ein Fehler (Exit 5), auch ein ungelöster Konflikt. Erzwungene Übergänge stehen in
einer eigenen Liste `forced`. Die Codes stehen in `docs/cli.md`, bitte wie bei E8
einmal ansehen.

**H2. Fehler, die niemand mehr beheben kann.** (3, 11)
Events sind unveränderlich. Ein verknüpfter Commit, der nach einem Rebase
verschwindet, führt bei `verify --repos` also dauerhaft zu Exit 5. Dasselbe gilt
für falsche Uhren: Liegt ein Link laut Uhrzeit nach dem Übergang, den er erlaubt
hat, bleibt `GUARD_NOT_MET` bestehen.
*Umgesetzt:* wörtlich als Fehler.
*Vorschlag:* `COMMIT_MISSING` nur für den aktuellen Commit und für Releases als
Fehler melden, für überholte Links als Warnung.

**H3. Fehlender Contract.** (11, E6)
Nach Abschnitt 11 müssen Contracts "auflösbar" sein, nach E6 darf ein Task auf
einen noch ungeschriebenen Contract verweisen.
*Umgesetzt:* Fehlt die Datei, ist es eine Warnung. Ungültige Pfade und Symlinks
sind Fehler.

**H4. Welche Tests wiederholt `--rerun`?** (11)
*Umgesetzt:* alle, die heute als bestanden gelten, außer bei abgebrochenen Tasks.
Weil `verify` nichts ändert, entstehen weder Events noch Logs.

**H5. `has_release` in der historischen Prüfung.** (11)
*Umgesetzt:* Ohne `--repos` wird nur geprüft, ob damals ein Commit und ein Release
verknüpft waren. Ob das Release den Commit enthielt, braucht das Code-Repo und
wird mit `--repos` geprüft.

**H6. Mindest-Git-Version.** (13)
*Umgesetzt:* In der README steht 2.17, abgeleitet aus den verwendeten Befehlen
(`git worktree remove`). Getestet ist nur 2.56.

**H7. Rust-Version in der CI.**
*Umgesetzt:* Die CI ist auf 1.89.0 festgelegt, die Mindestversion aus
`Cargo.toml`. Sie läuft bei jedem Push und Pull Request.

# Entschieden

Alle Entscheidungen stehen im Entscheidungsprotokoll von `DESIGN.md` (17). Die
Texte hier beschreiben den Stand vor der Entscheidung. Die Punkte A bis E stehen
in der git-Historie: `git show 48a484b:QUESTIONS.md`.

## F. Aus Phase 4

**F1. Was akzeptiert `--commit`?** (12.2)
Die Spezifikation nennt `<hash>`.
*Umgesetzt:* nur Hashes, auch abgekürzt und in Großschreibung. `HEAD` oder
Branch-Namen werden abgelehnt, dafür gibt es `$(git rev-parse HEAD)` und
`--branch`. Sieht ein Branch wie der abgekürzte Hash aus, wird ebenfalls
abgelehnt, dann hilft ein längerer Hash.
*Vorschlag:* Zusätzlich genau `HEAD` erlauben, weil "der Commit, den ich gerade
gemacht habe" der häufigste Fall ist. Gespeichert wird ohnehin der volle Hash.
*Entschieden:* Vorschlag übernommen, mit Warnung bei nicht sauberem Working Tree.

**F2. Branches von Remotes.** (8.4)
*Umgesetzt:* `--branch feature` meint nur den lokalen Branch, sonst muss der
Remote dabeistehen (`origin/feature`). Es wird nie automatisch ein Fetch
ausgeführt.
*Entschieden:* wie umgesetzt. Die Meldung nennt `origin/<name>` und `git fetch`.

**F3. `repo path` auf ein Verzeichnis ohne git-Repo.** (12.2)
*Umgesetzt:* Fehler `REPO_UNAVAILABLE` (Exit 6), der Pfad wird nicht gespeichert.
Ein Unterverzeichnis eines git-Repos ist erlaubt.

**F4. `has_release` in unvollständigen Klonen.** (9.3)
In einem Shallow Clone fehlt git ein Teil der Historie. `merge-base` kann dann
"nicht enthalten" melden, obwohl das Release den Commit enthält.
*Umgesetzt:* keine Sonderbehandlung, der Guard bleibt dann zu.
*Vorschlag:* In Phase 6 in der README erwähnen.
*Entschieden:* wie umgesetzt. Die Meldung nennt einen Shallow Clone als mögliche
Ursache.

**F5. Bestätigen eines Kopfes, der selbst eine Auflösung war.** (9.2, E1)
Bei Auflösungs-Events ist `from` rein informativ. Wurde der Kopf über die Regel
eines anderen Kopfes erreicht, gibt es `from -> to` womöglich nicht im Workflow.
*Umgesetzt:* wörtlich nach E1, dann ist `--force` nötig. Das betrifft nur zwei
Verzweigungen kurz hintereinander.
*Entschieden:* Spezifikation geändert (8.4, 9.2). `from -> to` ist bei jedem nicht
erzwungenen Event eine Regel. Erzwungene Köpfe brauchen auch beim Bestätigen
`--force`.

## G. Aus Phase 5

**G1. `from` beim Bestätigen eines Kopfes.** (8.4, F5)
"Zustand des Kopfes" und "`from -> to` ist immer eine Regel" widersprechen sich
beim Bestätigen: Der Zustand des Kopfes ist dort bereits das Ziel.
*Umgesetzt:* Die Regel hat Vorrang. `from` ist dann das `from` des bestätigten
Kopfes, zum Beispiel `open -> in_progress`. So steht es jetzt in `DESIGN.md`.

**G2. Was wird gelöscht, wenn ein Lauf abgestürzt ist?** (10.2)
Laut Spezifikation jeder git-Worktree, dessen Name mit `milepost-` beginnt. Das
träfe auch parallel laufende Tests und eigene Worktrees wie `milepost-feature`,
gerade bei der Entwicklung von Milepost selbst.
*Umgesetzt:* strenger. Der Name muss `milepost-<uuid>` sein, und die zugehörige
Sperrdatei muss existieren und frei sein. Das Betriebssystem gibt sie auch nach
einem Absturz frei.
*Vorschlag:* 10.2 entsprechend präzisieren.
*Entschieden:* Vorschlag übernommen.

**G3. Wiederholt `task move` fehlgeschlagene Tests?** (10.2)
Genannt sind nur "fehlende oder veraltete".
*Umgesetzt:* Nein, dafür gibt es `task test`. Tests laufen auch nur, wenn sonst
nichts den Übergang verhindert. Schlagen sie dabei fehl, meldet `task move`
`GUARD_FAILED` (Exit 4), `task test` dagegen `TEST_FAILED` (Exit 7).

**G4. Wann gibt es ein Event mit `error`?** (8.4, 10.1)
*Umgesetzt:* bei fehlendem Commit, nicht anlegbarem Worktree und nicht startbarem
Prozess. `task test` endet dann ebenfalls mit `TEST_FAILED`. Fehlt der Repo-Pfad,
ein Contract oder ein verknüpfter Commit, gibt es nur eine Fehlermeldung und kein
Event. Dasselbe gilt für einen Abbruch mit Strg+C (`INTERRUPTED`, Exit 1).
*Entschieden:* wie umgesetzt, in 10.1 und `docs/cli.md` eindeutig formuliert.

**G5. Prozesse, die ein Test im Hintergrund zurücklässt.** (10.1)
*Umgesetzt:* Sie werden auch nach einem normalen Ende beendet, sonst liefen sie im
gelöschten Worktree weiter. Beendet wird sofort (`SIGKILL`), ohne Zeit zum
Aufräumen.

**G6. Umgebung der Tests.** (10.3)
*Umgesetzt:* Die Tests erben alle Variablen außer `GIT_DIR`, `GIT_WORK_TREE` und
ähnlichen. Sonst würde git im Test das falsche Repo verwenden, wenn Milepost aus
einem git-Hook aufgerufen wird.

**G7. `test_hash` und `timeout`.** (8.4)
*Umgesetzt:* Ohne eigenes `timeout` fehlt der Schlüssel im gehashten JSON. Das
Maximum ist 2^53 - 1, weil RFC 8785 größere Zahlen nicht exakt darstellt.

**G8. Doppelpunkt in Test-IDs.** (E6)
*Umgesetzt:* Bei `--test` trennt der letzte Doppelpunkt vor dem `=` die Sekunden
ab. Folgt dort keine Zahl, ist das ein Fehler, damit `unit:2m=...` auffällt. IDs
mit Doppelpunkt sind nur direkt in `task.json` möglich.

**G9. Namen in `test_status`.** (12.3)
*Umgesetzt:* `passed`, `failed`, `timeout`, `error`, `missing`, `outdated`. Bitte
wie bei E8 einmal ansehen, danach sind sie stabil.
*Entschieden:* Werte wie in `test_run.result` (`pass`, `fail`, `timeout`, `error`),
dazu `missing` und `outdated`.

**G10. Windows.** (2)
*Umgesetzt:* Durch Prozessgruppen und Dateirechte ist die ganze Crate nur noch für
Linux und macOS gedacht. Getestet ist bisher nur Linux.
*Entschieden:* Der unix-spezifische Code ist gekapselt, die Crate kompiliert auch
unter Windows. Testläufe melden dort `UNSUPPORTED`.
