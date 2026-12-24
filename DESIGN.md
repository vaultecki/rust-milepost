# Milepost – Design-Notiz v3

Stand: 24.12.2026 · Status: Spezifikation und Ausgangspunkt für die Implementierung

## 1. Idee in einem Satz

Milepost ist ein lokaler, git-basierter Projekt- und Task-Tracker: Tasks mit konfigurierbarer Zustandsmaschine und Test-Gates, die auf Commits in beliebigen Code-Repos verweisen. Kein Server, Sync über git.

> Hinweis: Der Name ist noch nicht auf Verfügbarkeit geprüft (crates.io, GitHub, Marke).

## 2. Ziele und Nicht-Ziele

**Ziele**
- Erster Nutzer ist der Autor selbst (Dogfooding), Open Source unter **Apache-2.0**.
- Menschen und KI-Agenten sind gleichberechtigt. Jeder Lesebefehl unterstützt `--json`.
- Alles ist eine JSON-Datei im PM-Repo. Wer Schreibrechte im git hat, darf alles.
- Das Tool soll dem Arbeitsfluss nicht im Weg stehen: Es meldet Unstimmigkeiten (`verify`), blockiert aber nicht streng.

**Nicht-Ziele (MVP)**
- Rollen, Rechte, Authentifizierung, Benutzerverwaltung
- Gantt, Kanban, TUI, Web-UI, Webserver
- Eigener Sync-Mechanismus (Transport und Zusammenführung übernimmt git), automatische Übergänge per `sync`
- Story-Vorlagen, MCP-Server
- Integrationstests über mehrere Systeme
- Zuständige, Priorität, Labels, Schätzungen
- Automatische Migration und Versionierung von Workflows
- Windows-Unterstützung für die Testausführung (Linux und macOS zuerst)

## 3. Grundprinzipien (nicht verwässern)

1. **Das PM-Repo ist die einzige Quelle der Wahrheit.**
2. **Keine Dopplungen.** Abgeleitetes wird nie gespeichert (Task-Status, Story-Status, Kategorien, aktueller Commit, Teststatus).
3. **Append-only.** Alles, was wächst (Historie, Kommentare, Testläufe, Git-Links), sind einzelne Event-Dateien, die nie verändert werden.
4. **Gates sind Leitplanken, keine Sicherheit.** `verify` deckt Umgehungen auf, `--force --reason` erlaubt sie bewusst.
5. **Verträge statt Integrationstests.** Systemübergreifende Qualität entsteht durch ein gemeinsames Schema und Tests dafür auf beiden Seiten.
6. **Lokal, transparent, vollständig über die CLI bedienbar.**

## 4. Konzepte

- **PM-Repo**: Ein eigenes git-Repo mit Tasks, Stories, Meilensteinen, Workflows und Verträgen.
- **Code-Repos**: Beliebig viele andere Repos, im PM-Repo über Aliase bekannt.
- **Hierarchie**: Meilenstein → Story → Task.
- **Story**: fachliches Ziel, enthält keinen Code. Betrifft eine Story mehrere Systeme, gibt es **einen Task pro Teilsystem**.
- **Task**: gehört zu **genau einem** Code-Repo, hat einen Typ, Tests und Git-Verknüpfungen. Abhängigkeiten dürfen auch über Story-Grenzen hinweg bestehen.
- **Vertrag (Contract)**: JSON-Schema des Austauschformats unter `contracts/`. Der erste Task einer Story definiert typischerweise den Vertrag samt Tests, die Implementierungs-Tasks hängen davon ab.

## 5. Verzeichnisstruktur des PM-Repos

```
milepost.json                     Marker-Datei (identifiziert das PM-Repo)
repos.json                        Alias -> Remote-URL
workflows/<typ>.json              ein Workflow pro Task-Typ (code, test, doc, ...)
contracts/**/*.schema.json        Austauschformate, Unterordner erlaubt
milestones/<uuid>/milestone.json
stories/<uuid>/story.json
tasks/<uuid>/task.json            Stammdaten
tasks/<uuid>/events/<event-uuid>.json
.gitignore                        wird von `init` angelegt
.milepost/local.json              NICHT eingecheckt: Alias -> lokaler Pfad, Einstellungen
.milepost/logs/                   NICHT eingecheckt: Testausgaben
```

`init` legt `milepost.json`, die Standard-Workflows `code`, `test` und `doc` (siehe 9.1) und eine `.gitignore` an, die `.milepost/` und temporäre Schreibdateien (`*.tmp`) ausschließt.

## 6. Finden des PM-Repos

Reihenfolge:
1. Option `--pm <pfad>`
2. Umgebungsvariable `MILEPOST_PM`
3. Suche vom aktuellen Verzeichnis aufwärts nach einem Verzeichnis, das eine **`milepost.json`** enthält

Eine ähnliche Verzeichnisstruktur ohne Marker zählt nicht. Wird nichts gefunden, gibt es den Fehler `PM_NOT_FOUND` mit Hinweis auf `--pm` und `MILEPOST_PM`. Wer aus einem Code-Repo heraus arbeitet, setzt also `--pm` oder die Variable.

```json
{ "schema": 1, "name": "mein-projekt" }
```

## 7. Allgemeine Regeln für Dateien

- Jede Datei hat `"schema": <int>`. Zeitangaben sind **Unix-Sekunden**. IDs sind **UUIDv7**.
- Die CLI akzeptiert eindeutige ID-Präfixe wie git. Bei **mehrdeutigen Präfixen** gibt es einen Fehler mit der Liste der Treffer.
- **Unbekannte Felder werden beim Lesen ignoriert** (vorwärtskompatibel). **Eine höhere `schema`-Version als bekannt wird abgelehnt**, mit Meldung zu Datei, Feld und erwartetem Wert. Das gilt einheitlich für alle Dateitypen.
- **Arbeitsverzeichnis zählt:** Milepost liest den tatsächlichen Stand des Arbeitsverzeichnisses des PM-Repos, nicht den letzten Commit. `verify` warnt bei uncommitteten Änderungen im PM-Repo.
- **Atomare Schreibvorgänge für normale Dateien:** temporäre Datei im selben Verzeichnis anlegen, vollständig schreiben, `fsync`, per `rename` an den Zielnamen.
- **Event-Dateien werden nie überschrieben.** Ablauf: temporäre Datei im selben Verzeichnis schreiben und `fsync`en, dann per `hard_link` auf den endgültigen Namen veröffentlichen, danach die temporäre Datei löschen und das Verzeichnis `fsync`en. Existiert das Ziel bereits, bricht der Vorgang mit Fehler ab. Unterstützt das Dateisystem keine Hardlinks, wird auf exklusives Anlegen (`create_new`) des Zielnamens zurückgegriffen.
- Beschädigte oder unlesbare Dateien führen zu einer verständlichen Fehlermeldung mit Dateipfad, nie zu einem Panic.
- **Fehlende `.milepost/local.json` ist kein Fehler**, es gelten Standardwerte.
- Ein bereits initialisiertes PM-Repo wird von `init` nicht überschrieben, sondern mit klarer Meldung abgelehnt.
- Task-Stammdaten (Titel, Beschreibung) werden im MVP **direkt in `task.json` geändert** (von Hand). Git ist der Audit-Trail. Ein Änderungs-Event ist später möglich.
- Physisches Löschen von Tasks gibt es im MVP nicht, stattdessen den Zustand `cancelled`.
- **Zeit:** `at` ist eine Zeitangabe und **keine garantierte globale Reihenfolge**, weil Systemuhren abweichen können. Die ursächliche Reihenfolge von Transitions bestimmt `prev`. `(at, id)` dient nur der deterministischen Sortierung und Anzeige.
- **Commit-Hashes** sind für Milepost undurchsichtige Zeichenketten (volle Hashes). SHA-1- und SHA-256-Repos funktionieren dadurch ohne Sonderbehandlung.

## 8. Formate

### 8.1 `repos.json`
```json
{
  "schema": 1,
  "repos": {
    "core": "git@example.com:team/core.git",
    "dashboard": "git@example.com:team/dashboard.git"
  }
}
```

### 8.2 `.milepost/local.json` (lokal)
```json
{
  "schema": 1,
  "paths": { "core": "/home/me/src/core", "dashboard": "/home/me/src/dashboard" },
  "default_timeout": 60,
  "actor": "daniel"
}
```
- Standardwerte: `default_timeout` 60, `actor` aus `git config user.name`, `--as` überschreibt (z. B. `agent:claude`).
- Relative Pfade in `paths` gelten relativ zum Wurzelverzeichnis des PM-Repos.

### 8.3 `task.json`
```json
{
  "schema": 1,
  "id": "0193a5c2-7d4e-7b8a-9a0e-5c2b7e1d6f34",
  "type": "code",
  "story": "0193a5c0-....",
  "title": "Feature A im Grundsystem einbauen",
  "description": "Markdown-Text ...",
  "repo": "core",
  "depends_on": ["0193a5c1-...."],
  "contracts": ["contracts/feature-a/user.schema.json"],
  "tests": [
    { "id": "contract", "cmd": "make test-contract", "timeout": 120 }
  ]
}
```
- `type` ist der Name der Workflow-Datei, Standard beim Anlegen: `code`.
- `timeout` ist optional (ganze Sekunden, mindestens 1), sonst gilt `default_timeout`.
- Test-IDs sind innerhalb eines Tasks eindeutig, doppelte IDs sind ungültig.
- `contracts`: Pfade relativ zum PM-Repo, müssen unter `contracts/` liegen, dürfen kein `..` enthalten und nicht auf Symlinks zeigen.
- Der Status steht **nicht** hier.

### 8.4 Events
Dateiname: `tasks/<uuid>/events/<event-uuid>.json`. Gemeinsame Felder: `schema`, `id` (= Event-UUIDv7, entspricht dem Dateinamen), `at`, `by`, `type`. Sortierung aller Events eines Tasks: nach `at`, bei Gleichstand nach `id`.

**transition**
```json
{ "schema": 1, "id": "0193a5d0-...", "at": 1795810500, "by": "agent:claude",
  "type": "transition", "from": "review", "to": "done",
  "prev": ["0193a5cf-..."],
  "evidence": ["0193a5ce-..."] }
```
- `prev`: Liste der Transition-Event-IDs, auf denen dieses Event aufbaut. Erstes Event: `[]`. Normalfall: genau eine ID. **Mehrere IDs kennzeichnen ein Auflösungs-Event** für eine Verzweigung (siehe 9.2). Bei Auflösungen ist `from` der Ausgangszustand der Regel, die die Guards geliefert hat (siehe 9.2), sodass `from -> to` bei jedem nicht erzwungenen Event eine Regel im Workflow ist. Bei erzwungenen Auflösungen ist `from` der Zustand des neuesten Kopfes.
- `evidence`: nur bei nicht erzwungenen Übergängen, deren Regel den Guard `tests_pass` hat. Enthält die IDs der `test_run`-Events, auf die sich das Gate stützt (ein Event pro Test des Tasks). `task move` setzt das Feld automatisch.
- Erzwungene Übergänge zusätzlich: `"forced": true, "reason": "..."` (ohne `evidence`).

**comment**
```json
{ "schema": 1, "id": "...", "at": 1795810600, "by": "daniel", "type": "comment", "text": "Markdown ..." }
```

**link** (Git-Verknüpfung, das Repo ergibt sich aus `task.repo`)
```json
{ "schema": 1, "id": "...", "at": 1795810700, "by": "daniel", "type": "link",
  "kind": "branch", "value": "feature-a", "commit": "9fceb02..." }
```
- `kind`: `commit`, `branch`, `release` (Tag).
- `commit` ist **immer der zum Zeitpunkt des Links aufgelöste volle Commit-Hash**. Bei `kind: commit` entspricht `value` dem Hash. Branches und Tags sind veränderlich, deshalb gilt in der Historie nur der gespeicherte Hash.
- Ein Link mit nicht auflösbarem Ref wird abgelehnt.

**test_run**
```json
{ "schema": 1, "id": "...", "at": 1795810800, "by": "daniel", "type": "test_run",
  "test": "contract", "commit": "9fceb02...",
  "test_hash": "sha256:...", "contracts_hash": "sha256:...",
  "result": "pass", "exit_code": 0, "duration": 42 }
```
- `at` ist der Zeitpunkt des **Abschlusses** des Laufs (das Event wird erst danach geschrieben).
- `result`: `pass`, `fail`, `timeout`, `error`. `error` = Infrastrukturproblem (Worktree nicht anlegbar, Commit nicht gefunden, Prozess nicht startbar), dann mit Feld `message`, ohne `exit_code`.
- `test_hash` = SHA-256 über die **RFC-8785-kanonische** JSON-Darstellung (JSON Canonicalization Scheme) von `{"cmd": ..., "timeout": ...}` (nur das explizite `timeout`, nicht der lokale Standardwert).
- `contracts_hash` = SHA-256 über die nach Pfad sortierte Folge aus relativem Pfad und **rohen Dateibytes** aller `task.contracts`, oder `null` bei leerer Liste.
- Beide Hashes werden **zu Beginn des Laufs** aus den Dateien berechnet, die tatsächlich verwendet werden (Testdefinition und Contracts werden einmal gelesen und als Snapshot genutzt). Änderungen während des Laufs verändern das Ergebnis nicht.
- Die Testausgabe steht nicht im Event, sondern lokal (siehe 10.2).

### 8.5 Meilenstein und Story (Entwurf)
```json
{ "schema": 1, "id": "...", "title": "Release 1.0", "description": "..." }
```
```json
{ "schema": 1, "id": "...", "milestone": "...", "title": "Feature A", "description": "..." }
```

## 9. Zustandsmaschine

### 9.1 Workflow-Datei
Ein Workflow pro Task-Typ unter `workflows/<typ>.json`.

```json
{
  "schema": 1,
  "type": "code",
  "initial": "open",
  "states": {
    "open": {},
    "in_progress": {},
    "review": {},
    "done": { "final": "success" },
    "released": { "final": "success" },
    "cancelled": { "final": "cancelled" }
  },
  "transitions": [
    { "from": "open", "to": "in_progress", "guards": ["deps_done"] },
    { "from": "in_progress", "to": "review", "guards": ["has_commit"] },
    { "from": "review", "to": "in_progress" },
    { "from": "review", "to": "done", "guards": ["tests_pass"] },
    { "from": "done", "to": "released", "guards": ["has_release"] },
    { "from": "done", "to": "in_progress" },
    { "from": "cancelled", "to": "open" },
    { "from": "*", "to": "cancelled" }
  ]
}
```

**Gültigkeit:** Ein Workflow ist ungültig bei unbekanntem Guard-Namen, doppelten Übergängen (gleiches `from` und `to`), Verweisen auf nicht definierte Zustände oder mehr als einem Initialzustand.

**Abgeleitete Kategorien** (nicht gespeichert): Initialzustand → `todo`. `final: "success"` → `done`. `final: "cancelled"` → `cancelled`. Alle anderen → `active`. Dieselben vier Bezeichnungen gelten für Stories und Meilensteine (9.5).

**Endzustände dürfen ausgehende Übergänge haben**, auch zwischen `success` und `cancelled` (Reopen). Die Standard-Workflows enthalten dafür `done -> in_progress` und `cancelled -> open` ohne Guards, aber keinen Weg von `released` zurück nach `in_progress`. Der Status wird bei jedem Aufruf neu berechnet.

**Standard-Workflows** (von `init` angelegt): `code` (wie oben), `test` (Vertrag/Tests zuerst schreiben: `open -> in_progress -> done`, keine Tests), `doc` (gleicher Ablauf, kein Test-Gate). In `test` und `doc` steht `deps_done` auf `open -> in_progress` und `has_commit` auf `in_progress -> done`, Reopen und `* -> cancelled` wie bei `code`.

**Einschränkung (dokumentieren):** Workflows werden nicht versioniert. Ändert sich ein Workflow, kann sich die Bewertung alter Events verändern. `verify` meldet das als Warnung ("damals gültig, nach heutigem Workflow nicht mehr erlaubt"), ändert aber nichts.

### 9.2 Event-Kette, Verzweigungen, Auflösung

- Die Transition-Events eines Tasks bilden über `prev` einen gerichteten Graphen. Der Normalfall ist eine lineare Kette.
- **Kopf** = Transition-Event, auf das kein anderes Event über `prev` verweist.
- Gibt es **genau einen Kopf**, ist dessen `to` der Status (ohne Events: `initial`).
- Gibt es **mehrere Köpfe** (z. B. nach einem git-Merge paralleler Änderungen), ist das ein **Konflikt**:
  - `verify` meldet ihn mit den beteiligten Event-IDs.
  - Für die Anzeige gilt vorläufig der Kopf mit dem neuesten `(at, id)`.
  - Das Tool blockiert nichts. Das nächste `task move` übernimmt **alle aktuellen Köpfe** in `prev` und löst die Verzweigung damit auf. Eine automatische inhaltliche Konfliktlösung gibt es nicht.
- Beispiel: Agent A schreibt `open -> in_progress`, Agent B schreibt `open -> cancelled`, beide mit `prev: []`. Nach dem Merge gibt es zwei Köpfe, `verify` meldet den Konflikt, und die nächste Transition entscheidet verbindlich.
- Für ein **Auflösungs-Event** (mehrere `prev`) gelten die Guards der Regel, die vom Zustand des vorläufigen Kopfes zum Ziel führt, einschließlich `evidence`. Gibt es dort keine Regel, werden die übrigen Köpfe der Reihe nach geprüft (vom neuesten zum ältesten nach `(at, id)`), und die erste gefundene Regel gilt. Führt von keinem Kopf eine Regel zum Ziel, das Ziel ist aber selbst der Zustand eines Kopfes, wird dieser **bestätigt**: Es gelten die Guards der Regel, über die dieser Kopf erreicht wurde (`from -> to` seines Events), ebenfalls einschließlich `evidence`. Erst wenn auch das keine Regel ergibt, ist `--force` nötig. Ein erzwungener Kopf lässt sich nur mit `--force` bestätigen. Das Feld `from` des Auflösungs-Events ist der Zustand des Kopfes, von dem die Regel zum Ziel führt, beim Bestätigen das `from` des bestätigten Kopfes. Dadurch lässt sich auch ein Kopf bestätigen, der selbst eine Auflösung war. Eine Regel `* -> cancelled` passt immer, auch wenn ein Kopf bereits `cancelled` ist. `verify` kennt diese Sonderregel.
- Verweise in `prev` auf nicht existierende Events sowie Zyklen in der Kette meldet `verify` als Fehler.

### 9.3 Eingebaute Guards (feste Liste im MVP)

Der **aktuelle Commit** eines Tasks ist der `commit` des jüngsten `link`-Events mit `kind: commit` oder `kind: branch`. Ein `release`-Link ändert ihn nicht.

| Guard | Bedeutung |
|---|---|
| `deps_done` | Alle Tasks aus `depends_on` stehen in einem Zustand mit `final: "success"` |
| `has_commit` | Es gibt mindestens ein `link`-Event mit `kind: commit` oder `branch` |
| `tests_pass` | Siehe 9.4 |
| `has_release` | Es gibt ein `link`-Event mit `kind: release`, dessen `commit` den **aktuellen Commit enthält** (`git merge-base --is-ancestor <aktuell> <release.commit>` im Ziel-Repo) |

**Override:** `task move <id> <zustand> --force --reason "..."` ignoriert Guards, das Event bekommt `forced: true`. Der Übergang selbst muss im Workflow vorgesehen sein. Zwei Ausnahmen, in denen `--force` jeden definierten Zielzustand setzen darf:
- Der aktuelle Zustand ist im Workflow nicht (mehr) definiert.
- Es wird eine Verzweigung aufgelöst (siehe 9.2).

### 9.4 Regel für `tests_pass`

Für **jeden** Test des Tasks gilt:
1. Betrachtet werden alle `test_run`-Events dieses Tests mit `commit` = aktueller Commit.
2. Der **zeitlich neueste** davon (nach `(at, id)`, also nach Abschluss des Laufs) entscheidet, ältere zählen nicht.
3. Dieser muss `result: pass` haben **und** `test_hash` gleich dem aktuellen Hash der Testdefinition **und** `contracts_hash` gleich dem aktuellen Hash der referenzierten Contracts.

Daraus folgt:
- Kein Testlauf → nicht bestanden.
- Ein Lauf für einen anderen Commit zählt nicht. Ein neuer verknüpfter Commit macht alle bisherigen Ergebnisse ungültig.
- Eine geänderte Testdefinition (`cmd`, `timeout`) oder ein geänderter Contract macht bisherige Ergebnisse ungültig.
- `fail`, `timeout` und `error` gelten als nicht bestanden, auch wenn ein älterer Lauf grün war.
- Hat ein Task keine Tests, ist der Guard trivial erfüllt (dann ist `evidence` leer oder fehlt).

### 9.5 Abgeleiteter Zustand von Story und Meilenstein

Tasks (Kategorie), Stories und Meilensteine (Status) verwenden dieselben Bezeichnungen: `todo` (offen), `active` (in Arbeit), `done` (fertig), `cancelled` (abgebrochen).

- **Story:**
  - keine Tasks → `todo`
  - alle Tasks `cancelled` → `cancelled`
  - Sonst zählen abgebrochene Tasks nicht mit. Für die übrigen gilt:
    - alle `todo` → `todo`
    - alle `done` → `done`
    - sonst → `active`
- **Meilenstein:** gleiche Logik über seine Stories (abgebrochene Stories zählen wie abgebrochene Tasks).

## 10. Testausführung

### 10.1 Ablauf
1. Testdefinition und Contracts einmal lesen (Snapshot), `test_hash` und `contracts_hash` berechnen.
2. Aktuellen Commit des Tasks bestimmen. **Ist kein Commit oder Branch verknüpft: Fehlermeldung, es wird kein Event geschrieben.**
3. Repo über Alias auflösen (Pfad aus `.milepost/local.json`). Fehlt der Pfad: klare Fehlermeldung mit Hinweis, wie man ihn setzt.
4. Sicherstellen, dass der Commit im Repo existiert. **Ist er verknüpft, aber im Repo nicht vorhanden: `test_run`-Event mit `result: error`** und Hinweis "Commit nicht gefunden, bitte pushen oder fetchen".
5. Contracts bereitstellen: Die Snapshot-Dateien werden **mit ihrer relativen Pfadstruktur** in ein neues temporäres Verzeichnis **außerhalb des Worktrees** kopiert (kein Überschreiben vorhandener Dateien). Der Pfad steht in der Umgebungsvariable `MILEPOST_CONTRACTS_DIR`, z. B. `$MILEPOST_CONTRACTS_DIR/contracts/feature-a/user.schema.json`.
6. Sauberen Worktree mit **eindeutigem Namen** anlegen: `git worktree add --detach <tmp>/milepost-<uuid> <commit>`.
7. `cmd` im Worktree ausführen (Arbeitsverzeichnis ist der Worktree), mit Timeout. Bei Überschreitung wird die gesamte Prozessgruppe beendet, Ergebnis `timeout`. Misslingt das Beenden der Prozessgruppe, wird das gemeldet.
8. Worktree entfernen, temporäres Contracts-Verzeichnis löschen, `test_run`-Event schreiben.

### 10.2 Regeln
- Tests eines Tasks laufen **nacheinander**. Parallele Aufrufe desselben Tasks sind erlaubt, jeder Lauf hat einen eigenen Worktree, der Lauf mit dem neuesten Abschluss-`at` zählt.
- `task move` führt fehlende oder veraltete Tests selbst aus, `task test` führt sie explizit aus.
- **Aufräumen:** Vor jedem Testlauf läuft `git worktree prune`. Entfernt werden ausschließlich Worktrees, die git selbst als solche kennt, **deren Name genau `milepost-<uuid>` ist und** deren Sperrdatei `milepost-<uuid>.lock` daneben existiert und von keinem Prozess gehalten wird. Jeder Lauf hält seine Sperrdatei bis zum Ende, das Betriebssystem gibt sie auch nach einem Absturz frei. Parallele Läufe und eigene Worktrees wie `milepost-feature` bleiben dadurch unberührt. Es werden nie pauschal Verzeichnisse gelöscht. Wird die CLI während eines Laufs beendet, wird nach bestem Bemühen aufgeräumt (Signal-Handler), Reste bereinigt der nächste Lauf.
- **Logs:** `.milepost/logs/<test_run-Event-ID>.log`, stdout und stderr zusammengeführt, begrenzt auf etwa 1 MiB (das Ende bleibt erhalten). Ein fehlendes oder gelöschtes Log macht **nie** ein Testergebnis ungültig.
- `cmd` wird unter Linux und macOS über `sh -c` ausgeführt. Der frische Worktree enthält nur den Commit, Abhängigkeiten installiert `cmd` selbst, deshalb ist `timeout` pro Test überschreibbar.

### 10.3 Sicherheitshinweise (in der README dokumentieren)
- **Testbefehle im PM-Repo sind ausführbarer Code** und werden als vertrauenswürdig behandelt. Wer ein fremdes PM-Repo nutzt, sollte die `cmd`-Felder prüfen.
- Tests werden **nie automatisch** beim Klonen oder Abrufen ausgeführt, sondern nur durch ausdrücklichen Befehl.
- Ein Worktree ist **keine Sandbox**. Die Prozesse erben die Umgebungsvariablen des Aufrufers, einschließlich möglicher Secrets.

## 11. `verify`

Prüft das gesamte PM-Repo und **meldet nur**, es ändert und blockiert nichts. Ausgabe unterscheidet **Fehler** und **Warnungen**.

- Alle Dateien sind schemakonform, bekannte Schema-Version, Workflows nach 9.1 gültig.
- Workflow-Struktur: alle Zustände erreichbar, aus jedem nicht finalen Zustand führt ein Weg zu einem Endzustand, mindestens ein Endzustand mit `success`.
- Jeder Task hat einen existierenden Workflow-Typ, und sein Status existiert darin.
- Event-Kette: `prev`-Verweise existieren, keine Zyklen, `from` passt zum Vorgänger. **Verzweigungen (mehrere Köpfe) werden als Konflikt gemeldet.**
- Erzwungene Übergänge werden aufgelistet.
- **Historische Prüfung** (Replay) jedes nicht erzwungenen Übergangs mit Guards, beurteilt nach dem damaligen Stand der Events (`(at, id)` vor dem Übergang):
  - `has_commit` und `has_release` gegen die damaligen Link-Events des Tasks.
  - `tests_pass` anhand der `evidence`-Events: Sie müssen existieren, zum Task und Test gehören, `pass` sein und zum damals aktuellen Commit passen.
  - `deps_done` anhand des Zustands der Vorgänger zum Zeitpunkt `at` (bestmöglich, uhrenabhängig, nur Warnung).
  - Ist ein Guard nur deshalb nicht erfüllt, weil das belegende Event laut `at` nach dem Übergang liegt, das Event aber existiert, ist das eine **Warnung** ("Uhrenabweichung?"), kein Fehler.
- **Heutige Gültigkeit getrennt davon:** Weichen die in den `evidence`-Events aufgezeichneten Hashes von den heutigen Testdefinitionen oder Contracts ab, oder ist die Menge der Tests eine andere, meldet `verify` **"nicht vollständig verifizierbar"** als Warnung. Eine stillschweigende Annahme gibt es nicht. Die damalige Definition wird nicht aus der git-Historie rekonstruiert.
- Zyklen in `depends_on`.
- Warnung, wenn ein Task `active` ist, obwohl ein Vorgänger nicht mehr erfolgreich beendet ist (z. B. nach Reopen).
- Referenzen (`story`, `depends_on`, `repo`, `contracts`) sind auflösbar, Contract-Pfade erfüllen die Regeln aus 8.3.
- Warnung bei **uncommitteten Änderungen im PM-Repo**.
- Warnung, wenn die Remote-URL eines lokalen Pfads zu keinem Remote passt, der der URL in `repos.json` entspricht (ohne Beachtung von abschließendem `.git` oder `/`).
- Optional `--repos`: referenzierte Commits und Tags existieren im Ziel-Repo. Fehlt der aktuelle Commit oder ein Release, ist das ein Fehler, bei überholten Links (z. B. nach einem Rebase) eine Warnung. Außerdem wird geprüft, ob bei `has_release` das Release den Commit enthielt.
- Optional `--rerun`: Tests, die heute als bestanden gelten, werden erneut ausgeführt, außer bei abgebrochenen Tasks. Schlägt einer fehl, ist das ein Fehler, der Test und Exit-Code nennt. Es wird nichts gespeichert.
- Nicht erreichbare Code-Repos erzeugen eine Warnung, alle PM-Funktionen bleiben nutzbar.

## 12. CLI

### 12.1 Globale Optionen
`--json` (global für alle Befehle), `--pm <pfad>`, `--as <akteur>`.

### 12.2 Befehle (MVP)
```
milepost init
milepost repo add <alias> <url>            # und: repo path <alias> <pfad>
milepost milestone new <titel>
milepost story new <titel> [--milestone <id>]
milepost task new <titel> --story <id> --repo <alias> [--type code] [--depends-on <id>] [--test <id>=<cmd>] [--contract <pfad>]
milepost task move <id> <zustand> [--force --reason "..."]
milepost task link <id> --commit <hash> | --branch <name> | --release <tag>
milepost task test <id> [<test-id>]
milepost task comment <id> <text>
milepost list [tasks|stories|milestones]
milepost show <id>                         # zeigt auch die Events
milepost verify [--repos] [--rerun]
milepost version                           # Tool- und Schema-Versionen
```
Nach dem MVP: `task history`, `workflow list`, `repo list`, `task edit`.

### 12.3 Konventionen für Agenten
- **JSON ist ein stabiler öffentlicher Vertrag.** Menschenlesbare Ausgaben dürfen sich ändern. JSON-Felder und Fehlercodes werden nur mit einer Schemaänderung inkompatibel verändert.
- Erfolg: `{"ok": true, "data": { ... }}`
- Fehler: `{"ok": false, "error": {"code": "INVALID_TRANSITION", "message": "...", "details": { ... }}}`
- JSON ausschließlich auf **stdout**, Diagnose und Warnungen auf **stderr**.
- Bei `--json`: keine ANSI-Farben, keine interaktiven Rückfragen.
- Stabile **Exit-Codes** (Vorschlag, in der Implementierung festzuschreiben und zu dokumentieren): 0 Erfolg, 1 allgemeiner Fehler, 2 falsche Bedienung, 3 nicht gefunden oder mehrdeutige ID, 4 Übergang oder Guard nicht erfüllt, 5 `verify` hat Fehler gefunden, 6 Git- oder Repo-Problem, 7 Test fehlgeschlagen oder Timeout.
- **Stabilität bis 1.0:** Fehler- und Exit-Codes dürfen hinzukommen, bestehende ändern sich nicht. Die vollständige Liste steht in `docs/cli.md`.
- Beispielhafte Fehlercodes: `PM_NOT_FOUND`, `INVALID_TRANSITION`, `GUARD_FAILED`, `NOT_FOUND`, `AMBIGUOUS_ID`, `SCHEMA_ERROR`, `REPO_UNAVAILABLE`, `COMMIT_NOT_FOUND`, `TEST_FAILED`.
- `milepost version --json` liefert Tool-Version und unterstützte Schema-Versionen, damit Agenten Fähigkeiten erkennen können.

## 13. Umsetzung in Rust

- **git:** git-CLI über `std::process::Command`, gekapselt in einem Modul `git` mit kleiner Schnittstelle (Commit auflösen, Commit existiert, Vorfahre-Prüfung, Worktree anlegen und entfernen, Remote lesen, Status des PM-Repos). Ein späterer Wechsel auf `gix` bleibt möglich.
- **Crates:** `clap`, `serde`, `serde_json`, `uuid` (Feature `v7`), `jsonschema`, `sha2`, ein Crate für RFC-8785-Kanonisierung (oder eigene kleine Implementierung), `thiserror`/`anyhow`, für Timeouts zunächst Standardbibliothek (ggf. `wait-timeout`). Abhängigkeitslizenzen mit `cargo-deny` prüfen.
- **Lizenz:** Apache-2.0 (`LICENSE`, `license = "Apache-2.0"` in `Cargo.toml`).
- **JSON-Schemas** der eigenen Dateien liegen im Tool-Repo, sind versioniert und dokumentiert, weil andere Tools darauf aufbauen.
- Mindest-Git-Version, Forks und mehrere Remotes, Log-Details und Semver-Regeln gehören in die README.

**Verbindliche Strukturvorgabe:** ein eigenes Modul `projection/`, das **alle abgeleiteten Zustände** an einer Stelle berechnet (Task-, Story-, Meilenstein-Status, aktueller Commit, Teststatus, Konflikte, Abhängigkeiten). Keine andere Stelle berechnet diese Werte selbst.

**Übrige Struktur (Orientierung, nicht verbindlich):**
```
src/
  main.rs, cli.rs
  model/        task, story, milestone, event, workflow, config
  store/        Lesen/Schreiben (atomar), ID-Präfix-Auflösung, PM-Repo-Suche
  projection/   abgeleitete Zustände (verbindlich)
  workflow/     Engine, Guards
  git.rs        Wrapper um die git-CLI
  runner.rs     Testausführung
  verify.rs
  output.rs     JSON-Hülle, Fehler, Exit-Codes
schemas/        JSON-Schemas der Dateiformate
tests/          Integrationstests
```

## 14. Tests für Milepost selbst

**Ablauftest (Ende-zu-Ende):** PM-Repo initialisieren, Repo registrieren, Meilenstein, Story und Task anlegen, Commit verknüpfen, Tests ausführen, Task abschließen, Story-Status prüfen, `verify` ausführen.

**Gezielte Tests:**
- Finden des PM-Repos (Option, Variable, Aufwärtssuche, Marker fehlt).
- Verzweigte Events (parallele Transitions), Auflösung durch das nächste `move`.
- Ungültige Übergänge, Guard-Fehler, `--force`.
- Test-Gate nach 9.4: alter grüner Lauf nach neuem rotem, anderer Commit, geänderte Testdefinition, geänderter Contract, Timeout, `error`.
- `evidence` und historische Prüfung, inklusive "nicht vollständig verifizierbar" nach geänderter Testdefinition.
- Contracts mit gleichnamigen Dateien in verschiedenen Ordnern, ungültige Pfade (`..`, Symlink, außerhalb von `contracts/`).
- Story-Status: leer, alle abgebrochen, gemischt.
- Branch- und Tag-Links mit verändertem Ziel, `has_release` mit Tag vor und nach dem aktuellen Commit.
- Beschädigte, manipulierte und unbekannte Dateien (höhere Schema-Version, unbekannte Felder).
- Event-Anlage: bereits vorhandene Ziel-Datei, abgebrochene Schreibvorgänge (temporäre Dateien).
- Mehrdeutige ID-Präfixe, doppelte Test-IDs, Timeout 0, unbekannter Guard.
- Zyklen in `depends_on` und in `prev`.
- Parallele Testläufe, Änderung der Testdefinition während eines Laufs.
- Fehlgeschlagene Worktree-Anlage und Cleanup.

## 15. Reihenfolge der Umsetzung

Jede Phase muss vollständig getestet sein, bevor die nächste beginnt.

1. **Fundament:** Rust-Projekt, Modelle und JSON-Schemas, atomare Dateiablage (inkl. Event-Veröffentlichung per `hard_link`), UUIDv7 und ID-Präfixe, Schema-Validierung, PM-Repo-Suche.
2. **Workflow-Engine und Projection:** Zustandsmaschine, Übergänge, Guards (ohne Testausführung), Event-Kette mit `prev`, Verzweigungserkennung, Projektionen für Task, Story, Meilenstein.
3. **CLI:** `init` (inkl. Standard-Workflows `code`, `test`, `doc`), `repo`, `milestone`, `story`, `task new/move/comment`, `list`, `show`, `version`, JSON-Hülle, Fehlercodes, Exit-Codes.
4. **Git-Integration:** Repo-Auflösung über lokale Config, `task link` mit Auflösung zu Commit-Hashes, Vorfahre-Prüfung.
5. **Test-Runner:** Snapshot und Hashes, Worktrees, Contracts-Bereitstellung, Timeouts, `test_run`-Events, Guard `tests_pass` nach 9.4, `evidence`.
6. **`verify` und Stabilisierung:** vollständige Prüfungen inklusive historischem Replay, Edge Cases, Ende-zu-Ende-Tests, Dokumentation.
7. **Dogfooding:** Milepost verwaltet seine eigene Weiterentwicklung.

## 16. Regeln für den Coding-Agenten

1. Phasen strikt nacheinander bearbeiten. Eine Phase ist erst fertig, wenn ihre Tests grün sind. Erst dann die nächste beginnen.
2. **Keine eigenen Architekturentscheidungen.** Ist etwas in dieser Spezifikation nicht definiert oder widersprüchlich, wird die offene Frage in `QUESTIONS.md` mit einem Vorschlag notiert, statt sie stillschweigend zu entscheiden.
3. Diese Spezifikation wird nicht eigenmächtig geändert. Änderungsvorschläge stehen ebenfalls in `QUESTIONS.md`.
4. Alle abgeleiteten Zustände werden ausschließlich in `projection/` berechnet.
5. Kein `unwrap`/`expect` auf Eingabedaten und Dateiinhalten im Produktivcode. Fehler werden strukturiert nach 12.3 ausgegeben.
6. `cargo fmt` und `cargo clippy` sind sauber, Tests laufen mit `cargo test`.
7. Der Funktionsumfang bleibt auf den MVP beschränkt. Nicht-Ziele aus Abschnitt 2 werden nicht vorgezogen.

### Startauftrag (Vorschlag)
> Lies `DESIGN.md` vollständig. Setze **Phase 1 und 2** aus Abschnitt 15 um, einschließlich der dazugehörigen Tests aus Abschnitt 14. Beachte die Regeln aus Abschnitt 16. Halte offene Fragen in `QUESTIONS.md` fest, statt sie selbst zu entscheiden. Beginne nicht mit Phase 3, bevor ich die Ergebnisse geprüft habe.

## 17. Entscheidungsprotokoll

| Thema | Entscheidung |
|---|---|
| Speicherort | Dateien im PM-Repo, getrennt von Code-Repos |
| Auffinden des PM-Repos | `--pm`, `MILEPOST_PM`, Aufwärtssuche nach `milepost.json` |
| Task und Repo | Ein Task gehört zu genau einem Repo, Story bündelt mehrere |
| Zustand | Nur aus Events abgeleitet, nie gespeichert |
| Event-Ablage | Eine Datei pro Event, Dateiname = Event-UUIDv7, Veröffentlichung ohne Überschreiben (`hard_link`) |
| Konflikte | `prev` macht Verzweigungen erkennbar, `verify` meldet, nächstes `move` löst auf |
| Zeit | `at` ist keine globale Ordnung, Kausalität über `prev` |
| Workflows | Ein Workflow pro Task-Typ, Kategorien abgeleitet, Endzustände mit Ausgang erlaubt |
| Workflow-Änderungen | Nur melden, keine Migration, keine Versionierung (dokumentierte Einschränkung) |
| Test-Gate | Neuester Lauf pro Test und Commit zählt, `test_hash` und `contracts_hash` müssen passen |
| Historische Prüfung | `evidence` an Transitions, heutige Gültigkeit getrennt, Abweichungen als "nicht vollständig verifizierbar" |
| Hashes | RFC 8785 für Testdefinitionen, rohe Bytes für Contracts, berechnet zu Beginn des Laufs |
| Contracts | Im PM-Repo unter `contracts/`, mit Pfadstruktur außerhalb des Worktrees bereitgestellt, keine `..`, keine Symlinks |
| Links | Immer mit aufgelöstem Commit-Hash, Release muss aktuellen Commit enthalten |
| Story-Status | Alle abgebrochen = abgebrochen, leer = offen, sonst zählen abgebrochene Tasks nicht mit |
| Task-Bearbeitung | Von Hand in `task.json`, Git ist der Audit-Trail |
| Unbekannte Felder / Schema | Felder ignorieren, höhere Schema-Version ablehnen |
| Fehlende Config | Kein Fehler, Standardwerte |
| Arbeitsverzeichnis | Maßgeblich ist der Dateistand, nicht der letzte Commit, `verify` warnt bei uncommitteten Änderungen |
| Logs | Pro `test_run`-Event, begrenzt, nie Voraussetzung für Gültigkeit |
| Sicherheit | Testbefehle sind vertrauenswürdiger Code, Worktree ist keine Sandbox |
| Plattformen | Linux und macOS zuerst |

**Ergänzt am 24.12.2026.** Die Kürzel verweisen auf die ausführlichen Punkte in `QUESTIONS.md`.

| Punkt | Thema | Entscheidung |
|---|---|---|
| A1 | `tests_pass` | Auswertung und Teststatus erst in Phase 5, bis dahin ist der Guard für Tasks mit Tests gesperrt |
| A2 | Auflösung von Verzweigungen | Guards gelten auch hier, ohne passende Regel ist `--force` nötig (9.2) |
| A3 | Story-Status | Abgebrochene Tasks zählen nicht, solange es andere gibt (9.5) |
| A4 | `--force` | Ignoriert nur Guards. Jeden definierten Zielzustand erlaubt es nur bei undefiniertem aktuellem Zustand und bei Auflösungen (9.3) |
| A5 | Unlesbare Events | Status des Tasks unbekannt, `move` abgelehnt, Meldung nennt den Pfad der Datei |
| A6 | Sprache | Code, Kommentare, Meldungen und JSON-Ausgabe auf Englisch |
| B1 | PM-Repo-Suche | `--pm` und `MILEPOST_PM` nennen das Wurzelverzeichnis, kein Rückfall auf den nächsten Schritt |
| B2, B3 | Optionale Felder, fehlende Dateien | Listen und Beschreibungen sind beim Lesen optional, fehlendes `repos.json` und fehlende Verzeichnisse gelten als leer |
| B4 | IDs | Nur kanonische UUIDv7, Präfixe ohne Mindestlänge. Suche je Typ, `show` über Tasks, Stories und Meilensteine |
| B5, B6 | Namen und Pfade | Workflow-Typen nur aus `A-Z a-z 0-9 . _ -`, kein Symlink in irgendeinem Teil eines Contract-Pfads |
| B7 | Unbekannte Werte | Unbekannte Event-Typen und `kind`-Werte sind ungültig |
| B8 | `test_run` | `duration` in ganzen Sekunden, `exit_code` außer bei `error` optional |
| B9, B10, B11 | Dateien | Doppelte Schlüssel bekannter Felder ungültig, versteckte und fremde Dateien ignoriert, Verzeichnis-`fsync` auch nach `rename` |
| C1 | Platzhalter `*` | Gilt für alle Zustände außer dem Ziel selbst (Ausnahme: Auflösung), konkrete Regeln haben Vorrang |
| C2 | Initialzustand mit `final` | Kategorie `todo`, `deps_done` prüft nur `final` |
| C3 | Kette ohne Kopf | Das neueste Transition-Event vertritt den Kopf |
| C4, C5 | Unklare Tasks | `deps_done` nutzt den vorläufigen Status, Tasks ohne Kategorie halten die Story auf `active` |
| C6 | `has_release` | Ein passendes Release genügt |
| C7 | Aufbau | Eine Bibliothek, die CLI ist eine dünne Schicht darüber |
| D1 | Standard-Workflows | `init` legt `code`, `test` und `doc` an (5, 9.1) |
| D2 | Bestehende Dateien ändern | Direkt im JSON-Dokument, unbekannte Felder bleiben erhalten |
| D3 | `contracts_hash` | Vor Pfad und Inhalt steht jeweils die Länge als 8 Byte (Big Endian), doppelte Pfade zählen einmal |
| D4 | `task test` ohne Commit | Fehler, es wird kein Event geschrieben |
| E1 | Einen Kopf bestätigen | Ist das Ziel der Zustand eines Kopfes, gelten die Guards der Regel, über die er erreicht wurde. Vorrang haben Regeln von einem Kopf zum Ziel (9.2) |
| E2 | Reopen | `done -> in_progress` und `cancelled -> open` ohne Guards in allen Standard-Workflows, kein `released -> in_progress` (9.1) |
| E3 | `test` und `doc` | `deps_done` auf `open -> in_progress` (9.1) |
| E4 | `init` | Arbeitet in `--pm` oder im aktuellen Verzeichnis, ignoriert `MILEPOST_PM`, erhält vorhandene Dateien, führt kein `git init` aus, gibt außerhalb eines git-Repos einen Hinweis aus |
| E5 | Kein Akteur | Fehler, der `--as`, `actor` in `local.json` und `git config user.name` nennt |
| E6 | `task new` | Referenzen müssen existieren, ein fehlender Contract ist nur eine Warnung. Phase 5 ergänzt `--test <id>[:<sekunden>]=<cmd>` |
| E7 | `repo add`, `repo path` | Vorhandener Alias wird abgelehnt, ein Pfad wird ersetzt und absolut gespeichert |
| E8 | Fehler- und Exit-Codes | Liste in `docs/cli.md`. Bis 1.0 dürfen Codes hinzukommen, bestehende ändern sich nicht (12.3) |
| E9 | Vokabular | Einheitlich `todo`, `active`, `done`, `cancelled` für Tasks (`category`), Stories und Meilensteine (`status`). `state` und `"final": "success"` bleiben (9.1, 9.5) |
| F1 | `task link --commit` | Nimmt Hashes und zusätzlich genau `HEAD`, gespeichert wird der volle Hash. Ein nicht sauberer Working Tree gibt bei `HEAD` eine Warnung |
| F2 | `task link --branch` | Lokaler Branch oder Remote-Branch mit Namen des Remotes, kein automatischer Fetch |
| F3 | `repo path` | Der Pfad muss in einem git-Repo liegen |
| F4 | Shallow Clones | `has_release` bleibt zu und nennt den Shallow Clone als mögliche Ursache, README-Eintrag in Phase 6 |
| F5 | `from` bei Auflösungen | Ausgangszustand der Regel, die die Guards geliefert hat. Erzwungen: Zustand des neuesten Kopfes. Erzwungene Köpfe lassen sich nur mit `--force` bestätigen (8.4, 9.2) |
| G1 | `from` beim Bestätigen | Das `from` des bestätigten Kopfes, sodass `from -> to` immer eine Regel ist (8.4, 9.2) |
| G2 | Reste abgestürzter Läufe | Nur Worktrees `milepost-<uuid>` mit freier Sperrdatei werden entfernt (10.2) |
| G3 | `task move` und Tests | Führt fehlende und veraltete Tests aus, wenn nur sie den Übergang verhindern. Fehlgeschlagene wiederholt nur `task test` |
| G4 | Fehlende Commits | Kein Link am Task: Fehler ohne Event. Verknüpft, aber im Repo nicht vorhanden: `test_run` mit `error` (10.1) |
| G5 | Hintergrundprozesse | Werden auch nach normalem Testende sofort beendet, README-Notiz in Phase 6 |
| G6 | Umgebung der Tests | Alle Variablen außer `GIT_DIR`, `GIT_WORK_TREE` und ähnlichen |
| G7 | `test_hash` | Ohne eigenes `timeout` fehlt der Schlüssel, Maximum 2^53 - 1 |
| G8 | `--test` | Der letzte Doppelpunkt vor dem `=` trennt die Sekunden ab, sonst Fehler |
| G9 | `test_status` | Werte wie `test_run.result` (`pass`, `fail`, `timeout`, `error`), dazu `missing` und `outdated` |
| G10 | Windows | Die Crate kompiliert, Testläufe melden `UNSUPPORTED`. Windows-Tests und -CI gehören nicht zum MVP |
| H1 | Fehler und Warnungen | Was die Spezifikation nicht "Warnung" nennt, ist bei `verify` ein Fehler, auch ein Konflikt. Erzwungene Übergänge stehen in `forced`. Codes in `docs/cli.md` |
| H2 | Nicht behebbare Befunde | `COMMIT_MISSING` ist nur für den aktuellen Commit und Releases ein Fehler, sonst eine Warnung. Liegt nur die Uhrzeit des Belegs nach dem Übergang, ist das die Warnung `CLOCK_SKEW` (11) |
| H3 | Fehlender Contract | Warnung, ungültige Pfade und Symlinks sind Fehler |
| H4 | `--rerun` | Alle heute bestandenen Tests außer bei abgebrochenen Tasks, ohne Events und Logs. Ein Fehlschlag ist ein Fehler mit Test und Exit-Code (11) |
| H5 | `has_release` in `verify` | Ob das Release den Commit enthielt, wird nur mit `--repos` geprüft (11) |
| H6 | git-Version | Die README nennt nur getestete Versionen als gesichert (CI und 2.56). Ab 2.17 sollte es funktionieren, ist aber ungetestet |
| H7 | CI | Mindestversion (nur `cargo test`) und `stable` (fmt, clippy, test), jeweils auf Linux und macOS |

## 18. Offene Punkte (bewusst nach dem MVP)

- Namensprüfung (crates.io, GitHub, Marke) und Binary-Kürzel.
- Format von Story und Meilenstein, Kommentare dort, optionales Fälligkeitsdatum.
- Optionales `setup`-Feld pro Test oder Repo für Abhängigkeitsinstallation im frischen Worktree.
- Cache-Klon als Fallback, wenn kein lokaler Pfad gesetzt ist.
- Automatische Zuordnung über Commit-Trailer (`Task: <id>`) und `sync`.
- Workflow-Versionierung per Hash, Änderungs-Events für Stammdaten, eigene Guards, Labels, Zuständige, Priorität, MCP-Server, TUI, Windows.
