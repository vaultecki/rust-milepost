# Fragen zur Spezifikation

# Offen

Jeder Punkt nennt die offene Stelle in `DESIGN.md`, die umgesetzte Lesart und,
wo er davon abweicht, meinen Vorschlag.

Zurzeit keine.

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
