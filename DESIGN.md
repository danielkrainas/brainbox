# Brainbox Design Doc

### Purpose
Brainbox is a local-first desktop learning app for families. A parent (the admin)
installs it on a home computer, creates a profile for each child, and assigns
learning modules from one or more catalogs. Children sign in to their own
profile and work through their assignments. All of this happens without
accounts, a backend or an internet connection beyond fetching content.

Brainbox is a **shell**: it renders and runs content itself instead of handing
it off. Content comes from catalogs, which are static JSON files that anyone can
publish: a parent, a tutor, a co-op or a curriculum author.

### Goals
- Setup a parent can do in a couple of minutes: one password and a profile per child.
- Children only see what's assigned to them, and can't wander into admin settings.
- Content is just static files: a catalog plus Markdown, video, JSON quizzes or HTML.
- Progress is stored locally, survives catalogs going offline, and can be backed up.
- Third-party interactive content can't reach the app, the computer or other modules.
- Anything that leaves the computer is opt-in and anonymous.
- Brandable and forkable (name, logo, colours, built-in catalog).

### Non-goals
- No accounts, cloud sync or multi-device sync. A backup file is the way to move.
- No content authoring tools in the app.
- No grading workflows, messaging or teacher/class management.
- No payments or store.

### Roles and sessions
- **Admin:** one per install. It's protected by a password (Argon2id). It can
  manage students, catalogs, assignments, backups, settings and progress sharing.
  The admin session locks after a configurable idle time (default 10 minutes).
  The lock is enforced in the backend on every admin command, not just in the UI.
- **Students:** as many as needed. Each has a random UUID, a display name, an
  optional first name and an optional 4–8 digit PIN.
- **Sessions** live in memory only (`None`, `Student`, or `Admin`). Every start
  lands on the chooser. Failed sign-ins are throttled: 5 tries, then a 30-second
  pause.
- **Recovery:** there's no email. A forgotten password is recovered by restoring a
  backup or by erasing the profiles. Each needs a typed confirmation, not the
  password, because whoever has the computer already has the data.

### Content model
- **Catalog:** `{ name, publisher, icon, description, website, supportUrl, accent, courses[], modules[] }`.
  Relative URLs resolve against the catalog's own location, so a folder can be
  hosted anywhere or used from disk.
- **Course:** `{ id, title, description, subject, ages, icon, banner, modules[] }`.
  It's an ordered group of modules. Each is written inside it, or listed by the
  id of a top-level module.
  - **Membership:** a module belongs to at most one course. Top-level `modules[]`
    are the ones not in a course.
  - **Ids:** module ids are unique across the whole catalog, so a module's key
    doesn't depend on its course. Moving a module between courses keeps its
    progress.
  - **Parsing:** everything is flattened into one module list, and each module
    remembers its course.
  - **Assigning:** a course is assigned as all of its modules, and the student
    *follows* it. A follow remembers which of the course's modules it has seen;
    after each catalog refresh, modules it hasn't seen are assigned. A module
    unassigned by hand stays seen, so it isn't re-added.
  - **Done:** a course is done when every module is done. Progress has no
    course record.
- **Module:** `{ id, title, type, entry, subject, ages, tags, estimatedMinutes, completion, … }`.
  - **`type`** is `article`, `video`, `quiz`, `html` or `external`, and each module
    has a single `entry`.
  - **Key:** a module is identified across catalogs as `<sourceId>:<moduleId>`.
- **Completion rules:**
  - `view`: read or watched to the end.
  - `score`: reaches the `pass` mark.
  - `reported`: the HTML module says it's done.
  - `manual`: marked done.
  - `graded`: an admin grades it (printables), reaching `pass` if one is set.

  Each type has a default rule. The rule is applied in the backend from
  the player's reports (`opened`, `progress`, `finished`, `markDone` and
  `time`).

### Module runtime
- **Content server:** module files are served over a custom `bbmod://`
  scheme. Each module is confined to the folder its entry is in.
  - **Local files** support Range requests.
  - **Remote files** are network-first, with a per-file offline copy.
  - **Packages:** a module can instead ship as one zip (`package`). It's
    downloaded once (resumable, optional sha256), unpacked with zip-slip
    protection into the cache, and served from there, confined to the zip's top
    level. Assigned modules' packages are fetched in the background, so they
    work offline. Unused copies (old versions, modules gone from their catalog,
    removed catalogs; not turned-off ones) are pruned after catalog refreshes
    and from Settings. The admin sees each package's state on its module page.
- **Articles:** Markdown is rendered with pulldown-cmark, and all article HTML is
  sanitised with ammonia before it enters the app's page.
- **Quizzes:** the player gets questions without answers, and the backend scores a
  submission. Text answers are normalised for case and spacing.
- **HTML modules:** they run in `<iframe sandbox="allow-scripts">`.
  - **Isolation:** the frame has an opaque origin, and its responses carry a CSP
    that allows only `bbmod:`. It gets no Tauri globals, parent DOM, storage,
    network or IPC.
  - **Talking to the app:** `postMessage({ brainbox: 1, type: ready|progress|complete })`.
- **Videos:** `<video>`, from local files or remote URLs.
- **External modules:** opened in the system browser and completed manually.
- **Printables:** a PDF or image that the student prints, opened in the system
  viewer. Remote files are cached first, and only those file types can be
  opened. The student hands it in (progress status `submitted`), then an admin
  grades it with a score, or none, and an optional note. A grade below `pass`
  returns it to the student. The `answerKey` opens only for an admin. Its
  location isn't in the module view students get, and `bbmod://` serves a
  printable's entry file and nothing else.

### Data (app data folder)
| File | Contents |
|---|---|
| `profiles.json` | admin hash, students, profile settings |
| `assignments.json` | per-student assignments, with a title/type/course snapshot so lists still read correctly when a catalog is offline; followed courses |
| `progress/<id>.json` | per-module progress, plus an event log capped at 5,000 events |
| `sources.json`, `cache/` | followed catalogs, offline copies of catalogs and module files |
| `settings.json` | app settings, including the progress-sharing endpoint |

Writes are atomic (temp file + rename).

**Backups** hold all of it in one JSON file. Restoring re-adds catalogs by URL
and remaps source ids, so a backup moves between computers.

### Catalogs (sources)
- Any number of catalogs can be followed. They're added by an admin from Settings,
  or with a `brainbox://add?url=…` link that waits until an admin confirms.
- A fork can build one in with `catalogUrl`. That pins it, and turns adding
  catalogs off unless `allowAddingCatalogs` turns it back on.
- Catalogs refresh in parallel at startup and every 30 minutes, using
  ETag/Last-Modified. Each keeps its own offline copy.
- Removing a catalog keeps its assignments and progress. Re-adding it reconnects
  them.

### Progress sharing (opt-in)
- **Off by default.** When an admin sets an endpoint, events from the progress log
  are POSTed as `brainbox.progress/1`:
  - in batches of 200, oldest first;
  - after progress changes, every 5 minutes, and on demand;
  - marked sent only after a 2xx.
- **What's in an event:**
  - event id and time;
  - kind;
  - the student's local UUID;
  - module id;
  - catalog URL (local paths are hashed);
  - score and completion.

  Nothing else is sent.

### Updates
Brainbox can update itself from a static `version.json`:
- sha256 is required, and an Ed25519 signature is optional.
- `minimumVersion` can force an update.
- The release workflow builds and drafts a release for Linux, Windows and macOS.

Self-update is off in the default config until there's a release feed.

### Lineage
Brainbox was refactored out of Toybox, a launcher for sharing game builds. It
kept the config, the multi-catalog sources, offline caching, logging and
self-update. It dropped the game installer, runner and library, and added
profiles, the module runtime, assignments, progress, backups and sharing.
`docs/brainbox-plan.md` records the slices and the divergences.
