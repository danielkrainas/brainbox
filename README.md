# Brainbox

A local-first desktop learning app for families. A parent sets up the computer
once, adds a profile for each child, and assigns them learning modules from one
or more catalogs. Each child signs in with their own profile (optionally with a
PIN), works through what's assigned to them, and their progress is kept on the
computer. There are no accounts, and you don't need a server beyond static files.

Brainbox is a shell that runs the content itself. A catalog is a JSON file on any
static host, or on disk, that lists **modules**, optionally grouped into
**courses**. The module types are:

- **Articles:** Markdown or HTML to read.
- **Videos:** played in the app.
- **Quizzes:** scored by Brainbox. Answers never reach the page until the quiz is submitted.
- **Interactive HTML:** sandboxed pages that can report progress and a score.
- **External links:** web pages opened in the browser.

Brainbox can also share anonymous progress events with a server of your choice
(see [Progress sharing](#progress-sharing)). This is off by default.

Built with Rust and [Tauri 2](https://tauri.app). The UI is plain HTML, CSS and
JS in `ui/`, with no bundler. Brainbox grew out of Toybox, a launcher for sharing
early game builds. `docs/brainbox-plan.md` records how the refactor went and
where Brainbox differs from Toybox.

## Quick start

```bash
npm install          # installs the Tauri CLI
npm run demo         # generates two demo catalogs in examples/ (needs python3; ffmpeg for the video)
npm run dev          # debug builds load examples/launcher.json
```

The demo config has **Brainbox Starter** (`examples/demo/`) built in. It has one
module of every type, and two short courses. To try a second catalog, add
`examples/demo-science/catalog.json` ("Backyard Science Club") in
Settings → Catalogs.

Your data lives in the app data folder: `~/.local/share/dev.brainbox.app/` on
Linux, and Settings → Storage shows the path on every platform. To start
from scratch, close the app and delete that folder, or use **Forgot the
password? → Erase and start over** on the admin sign-in.

Linux needs the usual [Tauri prerequisites](https://tauri.app/start/prerequisites/),
such as WebKitGTK 4.1. Videos play through GStreamer, so install
`gstreamer1.0-plugins-good` and `gstreamer1.0-libav`, or the equivalents for your
distro. Without them, the player says the video can't play on this computer.

`npm run build` produces installers in `src-tauri/target/release/bundle/`:

| Platform | Installers |
|---|---|
| Linux | .deb, .rpm, .AppImage |
| Windows | .msi, .exe |
| macOS | .dmg, .app |

Run the tests with `cd src-tauri && cargo test`.

## Using it

**First run.** Onboarding asks for an admin password (at least 6 characters) and
at least one student. A student has:

| Field | Notes |
|---|---|
| Display name | Required. The name shown in the app. |
| First name | Optional. |
| PIN | Optional, 4–8 digits. |

You can also restore a backup from here.

**The chooser.** Every start, and every sign-out, lands on a screen of profile
tiles. Students tap their tile and enter their PIN if they have one. The admin
signs in with the password. After 5 wrong tries, sign-in pauses for 30 seconds.

**Students** see their assigned modules under **To do** and **Done**, with
progress bars and scores. Modules from a course are grouped under the course's
name, in course order. The first one still to do is marked **Next**, and the
course stays under To do until all of it is done. A module opens full-window in the player, and **Esc**
or **Back** returns to the list. Students only see what's assigned to them.

**The admin area** has a sidebar:

- **Dashboard:** each student's progress, overall and per module. It has filters,
  an expandable card for each student, and a recent-activity feed.
- **Family:** add, edit or remove students, set or clear PINs, and assign or
  unassign modules. This page also has the admin password and the inactivity lock
  (1–240 minutes, default 10).
- **Modules:** browse every catalog's courses and modules, filtered by type or
  subject. Open a course to **Assign course**, which assigns all of its modules and
  any added later,
  or open a module to **Assign** or **Preview** it. Previews are never recorded
  as progress.
- **News:** only when the config has an RSS/Atom feed.
- **Settings:**

  | Section | What's there |
  |---|---|
  | Updates | Brainbox's own updates and the news feed. |
  | Catalogs | Add or manage catalogs. |
  | Storage | Where the data lives. |
  | Progress sharing | Optional. See [Progress sharing](#progress-sharing). |
  | Backup | Export or restore a backup. |
  | Configuration | Which config file is in use. |
  | Help | Logs and diagnostics. |

The admin area locks itself after the inactivity timeout, and **Lock admin**
locks it straight away. The lock is enforced in the backend: every admin command
checks it, so it isn't just a UI timer.

**Forgot the password?** There's no recovery email. The admin sign-in offers two
ways back:

- **Restore a backup:** type `RESTORE` to confirm.
- **Erase and start over:** type `RESET` to confirm. This deletes profiles,
  assignments and progress, but keeps catalogs and settings.

## Catalog format

```json
{
  "version": "2026-11-28",
  "name": "Brainbox Starter",
  "publisher": "Brainbox",
  "description": "A sampler with one module of every kind Brainbox can run.",
  "icon": "art/catalog-icon.svg",
  "accent": "#3fb68b",
  "courses": [
    {
      "id": "fractions",
      "title": "Fractions: halves and quarters",
      "description": "Read, then check what you know.",
      "subject": "Math",
      "ages": "8-10",
      "modules": [
        { "id": "fractions-halves", "title": "Halves and quarters", "type": "article", "entry": "articles/halves.md" },
        {
          "id": "fractions-check",
          "title": "Fractions check",
          "type": "quiz",
          "entry": "quizzes/fractions.json",
          "estimatedMinutes": 5,
          "completion": { "mode": "score", "pass": 0.75 }
        }
      ]
    }
  ],
  "modules": [
    { "id": "count-along", "title": "Count along", "type": "video", "entry": "media/count-along.mp4" }
  ]
}
```

The catalog-level fields describe the catalog in Settings → Catalogs and when an
admin adds it, and they're all optional:

- `name`
- `publisher`
- `icon`
- `description`
- `website`
- `supportUrl`
- `accent` (a `#rrggbb` colour)

**Relative URLs resolve against the catalog**, so a folder holding
`catalog.json` and its content can be uploaded anywhere as-is, such as GitHub
Pages, S3 or a NAS share, or used straight from disk.

### Courses

A course is an ordered list of modules: read this, watch that, then take the quiz.
Its modules are written inside it, in order, either in full or as the id of a
top-level module (`"modules": ["plants-drink", { "id": "water-cycle", … }]`).
Top-level `modules` that no course lists are standalone, and a catalog can have
courses, standalone modules or both.

- **One course per module:** a module belongs to at most one course.
- **Ids are unique across the whole catalog,** whether a module is in a course or
  not. Moving a module into or out of a course keeps its assignments and progress.
- **Done:** a course is done when every module in it is done. Each module still
  follows its own completion rule.

| Course field | Meaning |
|---|---|
| `id` | Required. Letters, digits, `-`, `_` and `.`. Unique among the catalog's courses. |
| `title` | Required. |
| `modules` | The course's modules, in order: each one in the same format as top-level modules, or the id of a top-level module. |
| `description`, `subject`, `ages`, `tags`, `author` | Optional. Shown on the course page. |
| `icon`, `banner` | Optional artwork. Without it, Brainbox generates art. |

**Assigning a course** makes the student *follow* it: they get every module it
has now, and when the publisher adds a module later it's assigned to them the
next time the catalog refreshes. A module you unassign by hand stays
unassigned. **Stop following** on the student's page keeps what's assigned but
adds nothing new; unassigning the course on its page removes all of its modules
from that student.

### Modules

Each module needs these fields:

| Field | Meaning |
|---|---|
| `id` | Letters, digits, `-`, `_` and `.`. Unique within the catalog. |
| `title` | Shown on cards and in the player. |
| `type` | `article`, `video`, `quiz`, `html`, `external` or `printable`. |
| `entry` | The content file or URL. Relative to the catalog, or with a `package`, a path inside the zip. |

The rest are optional:

| Field | Purpose |
|---|---|
| `description` | Shown on the module page and on student cards. |
| `subject`, `ages`, `tags` | Shown on cards and used by the Modules filters. `ages` is free text, such as `"8-10"`. |
| `estimatedMinutes`, `author` | Shown on the module page. |
| `icon`, `banner` | Square and 16:9 artwork. Without them, Brainbox generates art. |
| `featured` | Reserved for highlighting a module; the UI doesn't use it yet. |
| `version` | A content revision, recorded with progress. Free text. |
| `completion` | How the module counts as done (below). |
| `package` | The module's files as one zip (below). |

### Packages

A module can ship as one zip instead of loose files. This suits HTML modules
with lots of assets, and modules that should work offline:

```json
{ "id": "shape-sorter", "type": "html", "entry": "index.html",
  "package": { "url": "packages/shape-sorter.zip", "sha256": "…", "size": 1319 } }
```

- **Format:** `"package": "shape-sorter.zip"` is short for `{ "url": … }`. The
  `url` is relative to the catalog. `entry` is a path inside the zip, and the
  module's files are served from the zip's top level.
- **Checks:** `sha256` (optional, recommended) is checked after downloading, and
  a mismatch is refused. `size` is only for showing progress.
- **Downloading:** Brainbox downloads the zip once, resuming it if interrupted,
  and unpacks it into its cache. After that the module works offline. Packages of
  assigned modules download in the background as soon as they're assigned, and
  opening a module that isn't ready yet shows the download's progress.
- **Updating:** a new `sha256`, or a new `version` when there's no `sha256`,
  makes Brainbox fetch the zip again. Reusing a URL with neither changed keeps
  the old copy. Old copies are deleted once the new one is unpacked.
- **Cleaning up:** after catalogs refresh, Brainbox also deletes packages of
  modules no longer in their catalog (or no longer packaged) and of catalogs you
  removed. A catalog that's only turned off keeps its packages. **Settings →
  Storage → Downloaded modules** shows how much space packages use, and
  **Clean up** removes unused copies straight away.
- **Seeing what's downloaded:** a packaged module's page says whether it's
  downloaded (and its size on disk), downloading, failed (with the error) or not
  downloaded yet, with **Download now** / **Try again**. A student's page notes
  assigned modules that are still downloading or failed.
- **Not for `external` modules.**

### Completion

| `mode` | Done when | Allowed for | Default for |
|---|---|---|---|
| `view` | the article is read to the end, or the video is watched to the end | article, video | article, video |
| `score` | the score reaches `pass` (0–1). Without `pass`, finishing counts. | quiz, html | quiz |
| `reported` | the HTML module says it's complete | html | html |
| `manual` | the student presses **I'm done** | any | external |
| `graded` | an admin grades it. With `pass`, the grade must reach it. | printable | printable |

Brainbox applies the rule in the backend. Every attempt is kept, along with the
latest and best score and the time spent.

### Module types

- **`article`:** `.md` (Markdown) or `.html`. Brainbox renders it and sanitises it
  before showing it, so scripts and event handlers are stripped. Images and links
  can be relative to the article.
- **`video`:** a video file, local or remote. Publish H.264/AAC MP4 for the widest
  support, especially on Linux.
- **`quiz`:** a JSON file. Brainbox shows the questions and scores the answers in
  the backend. Text answers ignore case and extra spaces.

  ```json
  { "title": "Fractions check", "shuffle": false, "questions": [
    { "id": "q1", "type": "single",   "prompt": "Which is bigger?", "choices": ["1/4", "1/2"], "answer": 1, "explain": "Halves are bigger than quarters." },
    { "id": "q2", "type": "multiple", "prompt": "Which equal one half?", "choices": ["2/4", "1/3", "3/6"], "answer": [0, 2] },
    { "id": "q3", "type": "text",     "prompt": "Write one half as a fraction.", "answer": ["1/2", "2/4"] }
  ]}
  ```

- **`html`:** an interactive page. It runs in a sandboxed frame with no access to
  Brainbox, other modules, storage, the network or the computer: only files from
  its own folder load. It talks to the app with `postMessage`:

  ```js
  parent.postMessage({ brainbox: 1, type: 'ready' }, '*');
  parent.postMessage({ brainbox: 1, type: 'progress', value: 0.5 }, '*');   // 0-1, shows a progress bar
  parent.postMessage({ brainbox: 1, type: 'complete', score: 0.9 }, '*');   // score optional, 0-1
  ```

  `examples/demo/interactive/` has a working example.
- **`external`:** an `http(s)` page opened in the system browser. Brainbox can't
  see what happens there, so it's completed manually.
- **`printable`:** a worksheet the student prints and does on paper. `entry` is
  a PDF or image (`pdf`, `png`, `jpg`, `jpeg`, `gif`, `webp`).

  ```json
  { "id": "fractions-worksheet", "type": "printable", "entry": "printables/fractions-worksheet.pdf",
    "answerKey": "printables/fractions-worksheet-key.pdf", "points": 5,
    "completion": { "mode": "graded", "pass": 0.6 } }
  ```

  - **`answerKey`** (optional): the grading guide or answer sheet, in the same
    file types. Only an admin can open it. Brainbox never sends its location
    to the student's screen, and won't serve it to modules.
  - **`points`** (optional): what the sheet is out of. It pre-fills grading.
  - **Printing:** **Print it** opens the file in the computer's own viewer, and
    the student prints from there. A remote file is saved to the cache first.
  - **Handing in:** the student presses **I've handed it in** when they give it
    to a grown-up. It then shows as **Handed in** on their page, on the module
    page and under **To grade** on the dashboard.
  - **Grading:** the admin enters how many were right out of `points`, or leaves
    both empty to just mark it done, and can add a note for the student. A grade
    below `pass` gives it back to the student to try again, and they see the
    score and note. The admin can grade a sheet that wasn't handed in through
    Brainbox, and regrade a finished one.
  - **What's shared:** grades are recorded as attempts, so progress sharing
    sends the score. The note stays on this computer.
  - **Without grading:** with `"completion": { "mode": "manual" }` the student
    just marks it done.

### How content is served

Module files are served from the folder the module's `entry` is in, and a module
can't read anything outside it.

- **Local files** support seeking.
- **Remote files** are fetched from the network first. Each file is cached once it
  has been opened, so a module that has been opened before still works offline.

Catalogs are re-checked at startup, every 30 minutes and on **Check now**. The
check uses `ETag` and `Last-Modified`, so an unchanged catalog costs one small
request.

## Catalogs

Admins add catalogs from Settings → Catalogs → **Add catalog** (a URL or a local
path), or with a link:

```
brainbox://add?url=https%3A%2F%2Fexample.com%2Fcatalog.json&name=Example%20Learning
```

`url` is required, must be http(s) and must be URL-encoded. `name` is optional and
used until the catalog provides its own. Brainbox comes to the front, fetches the
catalog, and asks an admin to confirm. It shows the catalog's publisher,
description and modules. If a student is signed in, the link waits until an admin
signs in. Nothing is added without confirmation.

From Settings → Catalogs, an admin can:

- Turn a catalog off, check it now, or remove it.
- Export the list and import it on another computer.

Removing a catalog keeps its assignments and progress, and adding the same URL
again reconnects them. Assignments keep a snapshot of each module's title and
type, so a student's list still reads correctly while a catalog is offline.

The `brainbox` scheme is declared in `tauri.conf.json` (`plugins.deep-link`):

- **Registration:** installers register it. The AppImage and the portable Windows
  build register it at startup. Debug builds don't, unless
  `BRAINBOX_REGISTER_PROTOCOL=1` is set.
- **Testing:** only the Linux side has been tested.

## Your data

Everything lives in the app data folder:

| File | Contents |
|---|---|
| `profiles.json` | The admin password hash, the students, and their PIN hashes. Passwords and PINs are hashed with Argon2id. |
| `assignments.json` | What's assigned to whom. |
| `progress/<studentId>.json` | Per-module progress and an event log (up to 5,000 events per student). |
| `sources.json`, `cache/` | Followed catalogs, plus offline copies of catalogs and module files. |
| `settings.json` | App settings: auto-download updates, the progress-sharing endpoint. |

**Backups.** Settings → Backup → **Export backup** writes
`brainbox-backup-YYYY-MM-DD.json` to Downloads. It contains everything:

- profiles, including the password and PIN hashes, so they keep working
- assignments
- progress
- the catalog list
- settings

It contains students' names, so keep it private. **Restore** works:

- from Settings,
- from the first-run screen, and
- from **Forgot the password?**

It works on another computer too: catalogs are re-added by URL and assignments
and progress reconnect to them. Restoring replaces everything on this computer
and signs everyone out.

## Progress sharing

Brainbox can send anonymous progress events to a server you run, for example a
tutor's or a co-op's dashboard. It's off until an admin enters an endpoint in
Settings → Progress sharing. The endpoint must be `https://`, or `http://` to
localhost for testing. Settings shows exactly what's sent.

Events are POSTed as JSON, in batches of up to 200, oldest first:

```json
{ "schema": "brainbox.progress/1", "sentAt": 1795850000, "events": [
  { "id": "5f0c…", "at": 1795849000, "kind": "completed",
    "profileId": "7d1e…", "moduleId": "fractions-check",
    "catalogUrl": "https://example.com/catalog.json", "score": 0.75, "completion": 1.0 }
]}
```

| Field | Meaning |
|---|---|
| `kind` | `opened`, `attempt` or `completed`. |
| `profileId` | The student's random local ID. Never a name. |
| `catalogUrl` | The catalog's address. A catalog on local disk is sent as `local:<hash>`, so a file path (which can contain a username) never leaves the computer. |
| `score`, `completion` | 0–1, or `null`. |
| `id` | Unique per event, so the server can de-duplicate. |

Nothing else is sent: no names, no answers, no device details.

Events are sent:

- after each bit of progress,
- every 5 minutes, and
- on **Send now**.

An event is marked sent only after a 2xx response, so events queue while offline
and are never lost. Turning sharing on also sends earlier history. Any 2xx counts
as accepted.

## Making it yours

`src-tauri/launcher.json` is compiled into the binary:

```json
{
  "name": "Brainbox",
  "tagline": "Learning at home, at your own pace",
  "logo": "https://example.com/logo.png",
  "catalogUrl": "https://example.com/catalog.json",
  "rssUrl": "https://example.com/news.xml",
  "updateUrl": "https://example.com/brainbox/version.json",
  "updatePublicKey": "…",
  "theme": { "primary": "#14161b", "accent": "#3fb68b" }
}
```

| Field | Meaning |
|---|---|
| `catalogUrl` | A built-in catalog. It can be turned off but not removed. Leave it empty to start with no catalogs. |
| `allowAddingCatalogs` | Let admins add other catalogs, including through `brainbox://` links. Defaults to `true` without a `catalogUrl` and `false` with one. |
| `rssUrl` | Optional. A news feed, shown in the admin area. |
| `updateUrl`, `updatePublicKey` | Optional. [Self-update](#updating-brainbox-itself). Empty by default. |
| `theme` | The whole palette, including light and dark, is derived from `primary` (the background) and `accent` (buttons and highlights). |

For a fork, also do the following:

- Change `productName` and `identifier` in `src-tauri/tauri.conf.json`. The
  identifier decides where data is stored.
- Replace the icons in `src-tauri/icons/`. `npx tauri icon logo.png` generates the
  set.

An existing build can be repointed without recompiling. The config is looked up
in this order:

| Priority | Location |
|---|---|
| 1 | `$BRAINBOX_CONFIG` (a path to a JSON file) |
| 2 | `launcher.json` next to the executable |
| 3 | `launcher.json` in the user config folder (Settings → Configuration shows the path) |
| 4 | *debug builds only:* `examples/launcher.json` |
| 5 | the compiled-in `src-tauri/launcher.json` |

URLs in the config can be `https://` URLs, `file://` URLs or plain paths. Relative
paths resolve against the config file.

## Updating Brainbox itself

When `updateUrl` is set, Brainbox keeps itself up to date from a static
`version.json`:

```json
{
  "version": "0.2.0",
  "minimumVersion": "0.1.5",
  "released": "2026-12-01",
  "notes": "Faster quizzes\nFixed a crash on exit",
  "page": "https://example.com/download",
  "platforms": {
    "linux":   { "url": "Brainbox_0.2.0_amd64.AppImage", "sha256": "…", "size": 91234567 },
    "windows": { "url": "Brainbox_0.2.0_windows_x64_portable.zip", "sha256": "…", "executable": "brainbox.exe" },
    "macos":   { "url": "Brainbox_0.2.0_macos_aarch64.app.zip", "sha256": "…" }
  }
}
```

| Field | Meaning |
|---|---|
| `version` | The current release. It's offered to older builds, compared numerically: `0.10.0` > `0.9.2`, and `1.0.0-beta` < `1.0.0`. |
| `minimumVersion` | *Optional.* Builds older than this must update. Modules won't open until they do, but only when the update can actually be installed or `page` is set. |
| `platforms` | One build per OS: `linux`, `windows`, `macos`, or `<os>-<arch>` such as `macos-aarch64` (the more specific key wins). |
| `sha256` | **Required.** Brainbox never replaces itself with unverified bytes. |
| `url` | The raw executable or AppImage, or a zip containing it. On macOS it must be a zip of the `.app`. Relative to `version.json`. |
| `page` | *Optional.* A manual download page, for installs that can't update themselves. |
| `allowDowngrade` | *Optional.* Also offer `version` to newer builds, to pull a bad release. |

Brainbox checks at startup, every 30 minutes, and on Settings → **Check now**. New
builds download in the background (Settings has a toggle for this). They're
swapped in on **Restart to update**, or the next time the app closes.

Some installs can update themselves:

- the AppImage, and
- Windows and macOS installs in a folder the user can write to.

System installs can't, such as the `.deb`/`.rpm` packages or an MSI under
`Program Files`. They link to `page` instead.

Debug builds never replace themselves. Set `BRAINBOX_ALLOW_SELF_UPDATE=1` to test
the flow.

To add a build to `version.json` by hand, run this once per platform:

```bash
python3 tools/publish-launcher.py path/to/version.json 0.2.0 \
    src-tauri/target/release/bundle/appimage/Brainbox_0.2.0_amd64.AppImage \
    --platform linux --notes "What changed" [--minimum 0.1.5] [--page https://…]
```

### Signed updates

A sha256 only proves the download matches `version.json`, and whoever controls
your update host could change both. With `updatePublicKey` set, Brainbox accepts
only a `version.json` whose `version.json.sig` holds a valid Ed25519 signature:

```bash
python3 tools/sign.py keygen ~/brainbox-signing.key   # once; prints the public key for launcher.json
python3 tools/sign.py sign path/to/version.json --key ~/brainbox-signing.key
```

Keep the private key out of the repo and back it up. Without it, existing installs
can't be updated automatically. To change keys, ship a release signed with the old
key whose `launcher.json` has the new public key. Both tools need only Python's
standard library.

### Releases with GitHub Actions

`.github/workflows/release.yml` builds every platform:

- Linux (x86_64)
- Windows (x64)
- macOS (Apple Silicon and Intel)

Bump `version` in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml`, then
push a matching tag:

```bash
git tag v0.2.0 && git push origin v0.2.0
```

It runs the tests and opens a **draft release** containing:

| File | For |
|---|---|
| `.AppImage`, `.deb`, `.rpm` | Linux installs. The AppImage is also the self-update file. |
| `-setup.exe`, `.msi` | Windows installers |
| `Brainbox_<version>_windows_x64_portable.zip` | The portable Windows build, and the self-update file |
| `.dmg` | macOS installs |
| `Brainbox_<version>_macos_<arch>.app.zip` | macOS self-update files |
| `version.json`, `version.json.sig` | The update manifest, pointing at this release's files. The `.sig` is only there if the `LAUNCHER_SIGNING_KEY` secret is set (`gh secret set LAUNCHER_SIGNING_KEY < ~/brainbox-signing.key`). |

Publish the draft, and builds with
`"updateUrl": "https://github.com/<owner>/<repo>/releases/latest/download/version.json"`
will see it.

- **Pre-releases:** tags like `v0.3.0-1` become pre-releases, which `latest`
  skips. MSI only accepts numeric suffixes.
- **Manual runs:** running the workflow by hand builds artifacts without creating
  a release.

The builds aren't code-signed, so Windows SmartScreen and macOS Gatekeeper warn on
first launch.

## How it behaves

- **Offline:**
  - Each catalog's last good copy is cached.
  - Module files are cached once opened.
  - Progress is always written locally first.
  - Settings → Catalogs marks any catalog that can't be reached as offline, and
    says when its copy was saved.
- **Privacy:**
  - Nothing leaves the computer unless an admin turns on progress sharing.
  - Diagnostics contain counts, not names.
- **Sandboxing:** HTML modules run in a sandboxed frame with an opaque origin and a
  strict content security policy. Article HTML is sanitised. Only the main window
  can call Brainbox's commands.
- **Logs and diagnostics:** Brainbox logs catalog checks, module loads and errors
  (including the UI's) to `brainbox.log` in the platform's log folder. The log is
  capped at 1 MB, plus one older file. Settings → Help opens that folder, and
  **Copy diagnostics** copies a plain-text report for a bug report.

## Project layout

```
src-tauri/src/
  lib.rs          Tauri commands, app setup, background refresh and sync loops
  state.rs        app state and data file paths
  config.rs       launcher.json loading
  profiles.rs     admin password, students, PINs (Argon2id)
  session.rs      who's signed in, admin idle lock, sign-in throttling
  sources.rs      the catalogs Brainbox follows (sources.json), export/import
  catalogs.rs     loading/refreshing catalogs, adding sources, brainbox:// links
  catalog.rs      catalog model
  module.rs       module manifest, types, completion rules
  assignments.rs  who's assigned what
  content.rs      the bbmod:// content server, article rendering/sanitising
  quiz.rs         quiz format and scoring
  progress.rs     per-student progress and event log
  backup.rs       backup export/restore
  sync.rs         optional anonymous progress sharing
  settings.rs     app settings
  location.rs     URL / local path handling, relative resolution
  download.rs     resumable, verified downloads and safe zip extraction
  packages.rs     zip module packages: download, verify, unpack, prefetch
  selfupdate.rs   self-update from version.json (optionally signed)
  news.rs         RSS/Atom parsing
  support.rs      log file, diagnostics report
ui/               index.html, styles.css, js/ (app, store, views, people, modules, player, dashboard, util, icons)
examples/         demo config + generator for two demo catalogs
tools/            publish-launcher.py (release manifests), sign.py (update signing)
docs/             brainbox-plan.md (refactor notes, formats, divergences from Toybox)
.github/          release workflow (GitHub Actions)
```

## License

This project is released under the [CC0 Public Domain Dedication](https://creativecommons.org/publicdomain/zero/1.0/).
You may fork, adapt, reuse, or ignore it freely.

[![Public Domain](https://licensebuttons.net/p/mark/1.0/88x31.png)](http://questioncopyright.org/promise)

> ["Make art not law"](http://questioncopyright.org/make_art_not_law_interview) - Nina Paley
