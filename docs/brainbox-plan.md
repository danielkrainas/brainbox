# Brainbox refactor plan

Brainbox is being refactored out of a Toybox clone. This file records the
order of work, the data models, and where Brainbox diverges from Toybox
patterns. Update it as slices land.

## Slices

| # | Slice | Status |
|---|-------|--------|
| 1 | Rename to Brainbox; local profile store; first-run onboarding; chooser; student home stub; admin Family page | **done** |
| 2 | Catalog model → learning modules (`modules[]` replaces `games[]`); module manifest; demo catalog rewritten | next |
| 3 | Assignments (admin assigns modules to students) + student dashboard listing assigned modules | |
| 4 | Module runtime: article (markdown/HTML), video, quiz, sandboxed HTML, external; record progress | |
| 5 | Admin progress dashboard (all / per student, expandable detail, empty states) | |
| 6 | Remove game-only code: installer, runner process mode, kept versions, downloads page, "Your games" sidebar | |
| 7 | Backup export/restore of the local store; optional anonymous progress events to a configured endpoint | |
| — | Docs pass: README, DESIGN.md, tools/*.py, release workflow artefact names | |

## Local data (app data dir, `dev.brainbox.app`)

| File | Owner | Contents |
|------|-------|----------|
| `profiles.json` | `profiles.rs` | admin password hash, students, profile settings |
| `assignments.json` | slice 3 | `{ studentId: [{ catalogUrl, moduleId, assignedAt }] }` |
| `progress/<studentId>.json` | slice 4 | per-module attempts, completion, score, timestamps |
| `sources.json`, `cache/` | unchanged from Toybox | followed catalogs + offline copies |
| `library.json`, `games/`, `downloads/` | Toybox legacy | removed in slice 6 |

`reset_local_data` (forgot-password recovery) must delete every
profile-scoped file above, not just `profiles.json`. Extend it when
assignments/progress land.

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

## Module manifest (proposal for slice 2)

Catalog entries become modules. Catalog-level fields (`name`, `publisher`,
`icon`, `accent`, …) are kept as-is.

```json
{
  "id": "fractions-intro",
  "title": "Introduction to fractions",
  "description": "…",
  "subject": "math", "ages": "8-10", "tags": ["fractions"],
  "icon": "…", "banner": "…",
  "estimatedMinutes": 15,
  "type": "quiz",                    // article | video | quiz | html | external
  "entry": "fractions/quiz.json",    // relative to the catalog
  "completion": { "mode": "score", "pass": 0.7 }  // view | score | manual | reported
}
```

`html` modules run in a sandboxed window and report progress through a small
postMessage API; `external` opens in the browser and can only be marked done
manually.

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
- **Self-update is off** (`updateUrl` is empty in `src-tauri/launcher.json`)
  until Brainbox has its own release feed and signing key.
- **New identifier** (`dev.brainbox.app`), so Brainbox doesn't share a data
  directory with an installed Toybox.
