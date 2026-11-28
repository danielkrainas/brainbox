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
| 4 | Module runtime: article (markdown/HTML), video, quiz, sandboxed HTML, external; record progress | next |
| 5 | Admin progress dashboard (all / per student, expandable detail, empty states) | |
| 6 | Remove game-only code: installer, runner process mode, kept versions, downloads page, "Your games" sidebar | |
| 7 | Backup export/restore of the local store; optional anonymous progress events to a configured endpoint | |
| — | Docs pass: README, DESIGN.md, tools/*.py, release workflow artefact names | |

## Local data (app data dir, `dev.brainbox.app`)

| File | Owner | Contents |
|------|-------|----------|
| `profiles.json` | `profiles.rs` | admin password hash, students, profile settings |
| `assignments.json` | `assignments.rs` | `{ students: { studentId: [{ id, sourceId, moduleId, catalogUrl, assignedAt, title, type, subject }] } }` |
| `progress/<studentId>.json` | slice 4 | per-module attempts, completion, score, timestamps |
| `sources.json`, `cache/` | unchanged from Toybox | followed catalogs + offline copies |
| `library.json`, `games/`, `downloads/` | Toybox legacy | removed in slice 6 |

`reset_local_data` (forgot-password recovery) must delete every
profile-scoped file above. It removes `assignments.json` then
`profiles.json`; add progress files there when they land.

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
`publisher`, `icon`, `accent`, …) are unchanged from Toybox. `games[]` still
parses for the dormant installer code and is never shown.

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

One `type` and `entry` per module for now. If multi-step modules (read, then
quiz) are wanted later, add an optional `steps[]` rather than overloading
`entry`.

### Draft runtime formats (finalised in slice 4)

Quiz (`type: "quiz"`, see `examples/make-demo.py`):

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
  several catalogs were added; Brainbox always uses its config theme, so
  `keepBranding` no longer does anything (remove it with the config cleanup).
- **Game pages are unreachable.** The admin nav is Family / Modules /
  Settings. Library, Downloads and game pages (and their JS) stay until
  slice 6 removes the game backend.
- **Self-update is off** (`updateUrl` is empty in `src-tauri/launcher.json`)
  until Brainbox has its own release feed and signing key.
- **New identifier** (`dev.brainbox.app`), so Brainbox doesn't share a data
  directory with an installed Toybox.
