# Fragen zur Spezifikation

# Offen

Jeder Punkt nennt die offene Stelle in `DESIGN.md`, die umgesetzte Lesart und,
wo er davon abweicht, meinen Vorschlag.

Zurzeit keine.

# Entschieden

Alle Entscheidungen stehen im Entscheidungsprotokoll von `DESIGN.md` (17). Die
Texte hier beschreiben den Stand vor der Entscheidung. Ältere Punkte stehen in der
git-Historie: F und G in `git show c90dfb6:QUESTIONS.md`, A bis E in
`git show 48a484b:QUESTIONS.md`.

## H. Aus Phase 6

**H1. Was ist bei `verify` ein Fehler, was eine Warnung?** (11)
*Umgesetzt:* Was die Spezifikation "Warnung" nennt, ist eine Warnung, alles andere
ein Fehler (Exit 5), auch ein ungelöster Konflikt. Erzwungene Übergänge stehen in
einer eigenen Liste `forced`. Die Codes stehen in `docs/cli.md`, bitte wie bei E8
einmal ansehen.
*Entschieden:* wie umgesetzt.

**H2. Fehler, die niemand mehr beheben kann.** (3, 11)
Events sind unveränderlich. Ein verknüpfter Commit, der nach einem Rebase
verschwindet, führt bei `verify --repos` also dauerhaft zu Exit 5. Dasselbe gilt
für falsche Uhren: Liegt ein Link laut Uhrzeit nach dem Übergang, den er erlaubt
hat, bleibt `GUARD_NOT_MET` bestehen.
*Umgesetzt:* wörtlich als Fehler.
*Vorschlag:* `COMMIT_MISSING` nur für den aktuellen Commit und für Releases als
Fehler melden, für überholte Links als Warnung.
*Entschieden:* Vorschlag übernommen. Ergänzung: Existiert das belegende Event und liegt nur
seine Uhrzeit nach dem Übergang, ist das die Warnung `CLOCK_SKEW`.

**H3. Fehlender Contract.** (11, E6)
Nach Abschnitt 11 müssen Contracts "auflösbar" sein, nach E6 darf ein Task auf
einen noch ungeschriebenen Contract verweisen.
*Umgesetzt:* Fehlt die Datei, ist es eine Warnung. Ungültige Pfade und Symlinks
sind Fehler.
*Entschieden:* wie umgesetzt.

**H4. Welche Tests wiederholt `--rerun`?** (11)
*Umgesetzt:* alle, die heute als bestanden gelten, außer bei abgebrochenen Tasks.
Weil `verify` nichts ändert, entstehen weder Events noch Logs.
*Entschieden:* wie umgesetzt. Ein Fehlschlag ist ein Fehler, der Test und Exit-Code nennt.

**H5. `has_release` in der historischen Prüfung.** (11)
*Umgesetzt:* Ohne `--repos` wird nur geprüft, ob damals ein Commit und ein Release
verknüpft waren. Ob das Release den Commit enthielt, braucht das Code-Repo und
wird mit `--repos` geprüft.
*Entschieden:* wie umgesetzt.

**H6. Mindest-Git-Version.** (13)
*Umgesetzt:* In der README steht 2.17, abgeleitet aus den verwendeten Befehlen
(`git worktree remove`). Getestet ist nur 2.56.
*Entschieden:* Die README nennt nur getestete Versionen als gesichert (CI und 2.56). Ab
2.17 sollte es funktionieren, ist aber ungetestet.

**H7. Rust-Version in der CI.**
*Umgesetzt:* Die CI ist auf 1.89.0 festgelegt, die Mindestversion aus
`Cargo.toml`. Sie läuft bei jedem Push und Pull Request.
*Entschieden:* Matrix aus Mindestversion (nur `cargo test`) und `stable` (fmt, clippy,
test), jeweils auf Linux und macOS.
