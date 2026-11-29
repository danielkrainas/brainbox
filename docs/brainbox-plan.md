# Brainbox refactor plan

Brainbox is being refactored out of a Toybox clone. This file records the
order of work, the data models, and where Brainbox diverges from Toybox
patterns. Update it as slices land.

## Slices

| # | Slice | Status |
|---|-------|--------|
| 1 | Rename to Brainbox; local profile store; first-run onboarding; chooser; student home stub; admin Family page | **done** |
| 2 | Catalog model → learning modules (`modules[]`); module manifest; admin Modules browser + module page; demo catalogs rewritten | **done** |
| 3 | Assignments (admin assigns modules to students) + student dashboard listing assigned modules | **done** |
| 4 | Module runtime: article (markdown/HTML), video, quiz, sandboxed HTML, external; record progress | **done** |
| 5 | Admin progress dashboard (all / per student, expandable detail, empty states) | **done** |
| 6 | Remove game-only code: installer, runner, library, game UI, `tools/publish.py` | **done** |
| 7 | Backup export/restore of the local store; optional anonymous progress events to a configured endpoint | **done** |
| — | Docs pass: README, DESIGN.md, tools/*.py, release workflow artefact names | **done** |
| 8 | Courses: ordered groups of modules in a catalog; course pages, assign a course, students' work grouped by course | **done** |
| 9 | Follow-the-course assignments: assigning a course follows it, and modules added later get assigned | **done** |
| 10 | Zip module packages: `package` on a module, downloaded once, verified, unpacked and served offline; assigned packages prefetched | **done** |
| 11 | Package cleanup and admin visibility: prune unused copies (auto + Settings), per-module download state with Download now / Try again | **done** |
| 12 | Printable modules: print a PDF/image worksheet, hand it in, admin grades it against an admin-only answer key (score + note, pass mark) | **done** |

## Local data (app data dir, `dev.brainbox.app`)

| File | Owner | Contents |
|------|-------|----------|
| `profiles.json` | `profiles.rs` | admin password hash, students, profile settings |
| `assignments.json` | `assignments.rs` | `{ students: { studentId: [{ id, sourceId, moduleId, catalogUrl, assignedAt, title, type, subject }] } }` |
| `progress/<studentId>.json` | `progress.rs` | `{ modules: { key: { status, progress, attempts, lastScore, bestScore, timeSpentSecs, … } }, events: [{ id, at, kind, moduleId, catalogUrl, score, completion }] }` |
| `sources.json`, `cache/` | unchanged from Toybox | followed catalogs + offline copies |
| `settings.json` | `settings.rs` | app-wide settings (auto-download updates, progress-sharing endpoint) |

`reset_local_data` (forgot-password recovery) must delete every
profile-scoped file above. It removes `progress/`, then
`assignments.json`, then `profiles.json`.

Assignments keep a snapshot (title, type, subject) refreshed on every
catalog change, so a student's list stays readable while a catalog is
offline, off or removed. Re-adding a removed catalog reuses its source id,
which reconnects its assignments. Removing a student drops their
assignments.

### profiles.json (v1)

```json
{
  "version": 1,
  "admin": { "passwordHash": "$argon2id$…", "createdAt": 1795851881 },
  "students": [
    { "id": "uuid-v4", "alias": "Rocket", "firstName": "Ada", "pinHash": null, "createdAt": 1795851881 }
  ],
  "settings": { "adminLockMinutes": 10 }
}
```

The student `id` is a random UUID and is the "local profile UUID" that
anonymous progress events will carry. Never send `alias` or `firstName`.

## Module manifest (`src-tauri/src/module.rs`)

Catalog entries live in `modules[]`. Catalog-level fields (`name`,
`publisher`, `icon`, `accent`, …) are unchanged from Toybox. Unknown fields
are ignored, so a Toybox catalog parses with no modules.

```json
{
  "id": "fractions-check",              // [A-Za-z0-9._-], unique per catalog
  "title": "Fractions check",
  "type": "quiz",                        // article | video | quiz | html | external
  "entry": "quizzes/fractions.json",     // relative to the catalog
  "version": "",                         // optional content revision
  "description": "…",
  "subject": "Math", "ages": "8-10", "tags": ["fractions"],
  "estimatedMinutes": 5, "author": "…",
  "icon": "…", "banner": "…", "featured": false,
  "completion": { "mode": "score", "pass": 0.75 }
}
```

Completion modes and defaults by type:

| mode | allowed for | default for |
|------|-------------|-------------|
| `view` (read / watched to the end) | article, video | article, video |
| `score` (optional `pass`, 0-1) | quiz, html | quiz |
| `reported` (module says it's done) | html | html |
| `manual` (student/admin marks done) | any | external |

`external` entries must resolve to http(s). A module is keyed across
catalogs as `<sourceId>:<moduleId>`.

One `type` and `entry` per module. Multi-step learning (read, then quiz) is
a **course**:

```json
"courses": [{ "id": "fractions", "title": "Fractions", "description": "…",
  "subject": "Math", "ages": "8-10", "icon": "…", "banner": "…",
  "modules": [ { "id": "fractions-halves", … }, { "id": "fractions-check", … } ] }]
```

How courses are handled (`catalog.rs`):

- **Ids:** course modules are written inline or listed by the id of a top-level
  module (a module can't be in two courses). `catalog::parse` checks module ids
  for uniqueness across the whole catalog (course and top-level modules together).
- **Flattening:** parsing moves every course module into `Catalog::modules`,
  tagging it with `Module::course` (`{ id, title }`). It also records the order
  in `Course::module_ids`, so every existing lookup by `<sourceId>:<moduleId>`
  is unchanged.
- **Assignments** snapshot the module's course, refreshed with the other
  snapshot fields, so grouping survives a catalog going offline.
- **Follows** (`assignments.json` `follows`, slice 9): assigning a course
  records a `Follow { id, sourceId, courseId, catalogUrl, title, seen[] }` and
  assigns its modules. `Assignments::sync_follows` runs after every catalog
  change (with the snapshot refresh) and assigns course modules not in `seen`.
  Hand-unassigned modules stay in `seen`, so they aren't re-added. Backups
  remap follows' source ids like assignments.
- **No course progress record:** course completion is derived (every module
  done). Progress and sync don't change.
- **Possible follow-ups:**
  - optional sequencing, where a module unlocks after the previous one;
  - course-level progress on the dashboard.

### Runtime formats

Quiz (`type: "quiz"`, `src-tauri/src/quiz.rs`). Text answers ignore case and
spacing; the player never receives answers until the attempt is submitted:

```json
{ "title": "…", "shuffle": false, "questions": [
  { "id": "q1", "type": "single",   "prompt": "…", "choices": ["…"], "answer": 1, "explain": "…" },
  { "id": "q3", "type": "multiple", "prompt": "…", "choices": ["…"], "answer": [0, 1, 3] },
  { "id": "q4", "type": "text",     "prompt": "…", "answer": ["2/4", "1/2"] }
]}
```

HTML modules report to the shell with
`parent.postMessage({ brainbox: 1, type, ... }, '*')` where `type` is
`ready`, `progress` (`value` 0-1) or `complete` (optional `score` 0-1).

## Module runtime (slice 4)

- **Serving:** `bbmod://localhost/<sourceId>/<moduleId>/<path>` (Windows:
  `http://bbmod.localhost/…`) maps to the folder the module's entry is in;
  requests can't leave it. Local files support Range requests. Remote files
  are network-first with a copy in `cache/modules/` for offline use (per
  file, once opened). Whole-module bundle downloads for offline use are a
  later option (the old installer could be repurposed).
- **Articles:** markdown via pulldown-cmark; all article HTML is sanitised
  with ammonia before entering the shell's page.
- **HTML modules:** `<iframe sandbox="allow-scripts">` (opaque origin) plus a
  response CSP that allows only `bbmod:`. Verified with a probe module: no
  Tauri globals, no parent/storage access, no network or IPC.
- **Video:** `<video>` on bbmod (local) or the remote URL. On Linux it
  depends on the system's GStreamer codecs (gst-plugins-good / -libav);
  without them the player says the video can't play here. Publish H.264/AAC
  MP4 for the widest support.
- **Progress:** the player reports `opened`, `progress`, `finished` (with
  score), `markDone` and `time`; `progress.rs` applies the module's
  completion rule. Admin previews are never recorded.

## Backup & restore (slice 7)

`backup.rs`: one JSON file (`brainbox-backup-YYYY-MM-DD.json`, written to
Downloads) holding profiles (with password/PIN hashes), assignments,
progress, the catalog list and settings. It contains students' names, so
the UI says to keep it private. Restoring is a recovery path like the reset
(no password, typed RESTORE); it re-adds catalogs by URL and rewrites
assignment/progress keys to this computer's source ids, writes profiles
last, and signs everyone out.

## Progress sharing (slice 7)

`sync.rs`, off until an admin sets an endpoint (https, or http to
localhost). Events from the progress log are POSTed in batches of 200 after
progress changes, every 5 minutes, and on "Send now":

```json
{ "schema": "brainbox.progress/1", "sentAt": 1795850000, "events": [
  { "id": "uuid", "at": 1795849000, "kind": "opened|attempt|completed",
    "profileId": "student uuid", "moduleId": "fractions-check",
    "catalogUrl": "https://…/catalog.json", "score": 0.75, "completion": 1.0 } ] }
```

Nothing else is sent. Catalogs on local disk are sent as `local:<hash>` so a
path (which can contain the user's name) never leaves the machine. Events
are marked sent only after a 2xx; `id` lets the receiver de-duplicate.

## Divergences from Toybox

- **Sessions and an admin gate.** Toybox had a single implicit user. Brainbox
  keeps an in-memory session (`session.rs`); catalog/library mutations call
  `AppState::require_admin`, which also enforces the inactivity lock. The UI
  has its own idle timer and a throttled `touch_admin` heartbeat.
- **Full-window screens.** Onboarding, the chooser and the student home render
  into `#screen` instead of the sidebar + page shell, which is now the admin
  area. `body[data-mode]` switches between them.
- **`brainbox://` links wait for an admin.** Add-catalog links queue in the
  backend until an admin signs in (students see a toast).
- **The shell keeps its own theme.** Toybox switched to a neutral theme once
  several catalogs were added; Brainbox always uses its config theme
  (`keepBranding` was removed; old configs with it still load).
- **No game library.** Toybox's installer, runner (native processes and game
  windows), library, kept versions and their UI are gone. The resumable
  download + safe zip extraction survive in `download.rs` for self-update
  (and could serve whole-module offline bundles later). The self-update
  "must update" gate now blocks opening modules instead of launching games.
- **Self-update is off** (`updateUrl` is empty in `src-tauri/launcher.json`)
  until Brainbox has its own release feed and signing key.
- **New identifier** (`dev.brainbox.app`), so Brainbox doesn't share a data
  directory with an installed Toybox.
