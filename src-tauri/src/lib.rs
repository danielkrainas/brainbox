mod assignments;
mod backup;
mod catalog;
mod catalogs;
mod config;
mod content;
mod error;
mod download;
mod location;
mod module;
mod news;
mod packages;
mod profiles;
mod progress;
mod quiz;
mod selfupdate;
mod session;
mod settings;
mod sources;
mod state;
mod support;
mod sync;
mod util;

use std::collections::HashMap;
use std::sync::{Mutex, RwLock};
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, RunEvent};
use tauri_plugin_opener::OpenerExt;

use assignments::{Assignment, Assignments, Follow};
use catalogs::{AddRequest, CatalogView, Preview};
use error::{Error, Result};
use settings::Settings;
use util::write_atomic;
use location::{resolve_image, Location};
use news::NewsItem;
use profiles::{NewStudent, ProfileStore, ProfilesView, StudentView};
use session::{Session, SessionView};
use sources::{ExportedSource, SourceList};
use state::{state, AppState, Paths};

/// How often the catalog is re-checked in the background.
const REFRESH_INTERVAL: Duration = Duration::from_secs(30 * 60);

// ---------------------------------------------------------------- views

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigView {
    name: String,
    tagline: Option<String>,
    logo: Option<String>,
    catalog_url: Option<String>,
    allow_adding_catalogs: bool,
    /// The `brainbox://` scheme, for showing example links.
    protocol: &'static str,
    rss_url: Option<String>,
    update_url: Option<String>,
    theme: config::Theme,
    source: String,
    user_config_path: Option<String>,
    warnings: Vec<String>,
    platform: &'static str,
    app_version: String,
    data_dir: String,
}




// ---------------------------------------------------------------- commands

#[tauri::command]
fn get_config(app: AppHandle) -> ConfigView {
    let st = state(&app);
    let cfg = st.config.read().unwrap();
    ConfigView {
        name: cfg.config.name.clone(),
        tagline: cfg.config.tagline.clone(),
        logo: resolve_image(&cfg.config.logo, cfg.base.as_ref()),
        catalog_url: cfg.catalog_location().map(|l| l.map(|l| l.display()).unwrap_or(cfg.config.catalog_url.clone())),
        allow_adding_catalogs: cfg.config.allows_adding(),
        protocol: catalogs::PROTOCOL,
        rss_url: cfg.rss_location().and_then(|r| r.ok()).map(|l| l.display()),
        update_url: cfg.update_location().and_then(|r| r.ok()).map(|l| l.display()),
        theme: cfg.config.theme.clone(),
        source: cfg.source.clone(),
        user_config_path: config::user_config_path(&app).map(|p| p.display().to_string()),
        warnings: cfg.warnings.clone(),
        platform: std::env::consts::OS,
        app_version: app.package_info().version.to_string(),
        data_dir: st.paths.data.display().to_string(),
    }
}

/// Modules from every enabled catalog, plus the catalogs themselves.
/// `refresh` re-checks them all (`source` limits that to one).
#[tauri::command]
async fn get_catalog(app: AppHandle, refresh: bool, source: Option<String>) -> CatalogView {
    let loaded = state(&app).catalogs_loaded.load(std::sync::atomic::Ordering::Relaxed);
    if refresh || !loaded {
        catalogs::refresh(&app, if loaded { source.as_deref() } else { None }).await;
    }
    catalogs::catalog_view(&state(&app))
}

// ---------------------------------------------------------------- sources

#[tauri::command]
async fn preview_source(app: AppHandle, url: String, from_link: bool) -> Result<Preview> {
    state(&app).require_admin(&app)?;
    catalogs::preview(&app, &url, from_link).await
}

#[tauri::command]
async fn add_source(app: AppHandle, url: String, name: Option<String>) -> Result<String> {
    state(&app).require_admin(&app)?;
    catalogs::add(&app, &url, name).await
}

#[tauri::command]
async fn import_sources(app: AppHandle, entries: Vec<ExportedSource>) -> Result<usize> {
    state(&app).require_admin(&app)?;
    catalogs::import(&app, entries).await
}

#[tauri::command]
fn remove_source(app: AppHandle, id: String) -> Result<()> {
    state(&app).require_admin(&app)?;
    catalogs::remove(&app, &id)
}

#[tauri::command]
async fn set_source_enabled(app: AppHandle, id: String, enabled: bool) -> Result<()> {
    state(&app).require_admin(&app)?;
    catalogs::set_enabled(&app, &id, enabled).await
}

#[tauri::command]
fn export_sources(app: AppHandle) -> Result<String> {
    state(&app).require_admin(&app)?;
    catalogs::export(&app)
}

/// `brainbox://add` links received so far (and not yet shown).
#[tauri::command]
/// They stay queued until an admin is signed in.
fn take_pending_links(app: AppHandle) -> Vec<AddRequest> {
    let st = state(&app);
    if st.require_admin(&app).is_err() {
        return Vec::new();
    }
    let links = std::mem::take(&mut *st.pending_links.lock().unwrap());
    links
}

#[tauri::command]
async fn get_news(app: AppHandle) -> Result<Vec<NewsItem>> {
    let st = state(&app);
    let loc = match st.config.read().unwrap().rss_location() {
        None => return Ok(vec![]),
        Some(l) => l?,
    };
    let cache_file = st.paths.cache.join("news.xml");
    match loc.fetch(&st.client).await.and_then(|b| news::parse(&b).map(|n| (b, n))) {
        Ok((bytes, items)) => {
            let _ = write_atomic(&cache_file, &bytes);
            Ok(items)
        }
        Err(e) => std::fs::read(&cache_file).ok().and_then(|b| news::parse(&b).ok()).ok_or(e),
    }
}














// ---------------------------------------------------------------- profiles & session

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionState {
    profiles: ProfilesView,
    session: SessionView,
}

fn lock_timeout(st: &AppState) -> Duration {
    Duration::from_secs(u64::from(st.profiles.lock().unwrap().settings.admin_lock_minutes) * 60)
}

fn session_state(st: &AppState) -> SessionState {
    let timeout = lock_timeout(st);
    let mut session = st.session.lock().unwrap();
    session.expire_if_idle(timeout);
    SessionState { profiles: st.profiles.lock().unwrap().view(), session: session.view() }
}

fn set_session(app: &AppHandle, s: Session) {
    *state(app).session.lock().unwrap() = s;
    let _ = app.emit("session://changed", ());
}

/// Argon2 is deliberately slow; keep it off the async workers.
async fn hash_secret(secret: String) -> Result<String> {
    tauri::async_runtime::spawn_blocking(move || profiles::hash_secret(&secret))
        .await
        .map_err(|e| Error::msg(e.to_string()))?
}

async fn verify_secret(secret: String, hash: String) -> bool {
    tauri::async_runtime::spawn_blocking(move || profiles::verify_secret(&secret, &hash)).await.unwrap_or(false)
}

/// Profiles (no secrets) and who is signed in.
#[tauri::command]
fn get_session(app: AppHandle) -> SessionState {
    session_state(&state(&app))
}

/// First run: set the admin password and create the first students. The
/// parent is left signed in as admin.
#[tauri::command]
async fn complete_onboarding(app: AppHandle, password: String, students: Vec<NewStudent>) -> Result<SessionState> {
    profiles::validate_password(&password)?;
    if state(&app).profiles.lock().unwrap().is_set_up() {
        return Err(Error::msg("Brainbox is already set up."));
    }
    let hash = hash_secret(password).await?;
    state(&app).update_profiles(&app, |p| p.onboard(hash, students))?;
    set_session(&app, Session::Admin { last_active: std::time::Instant::now() });
    Ok(session_state(&state(&app)))
}

#[tauri::command]
async fn sign_in_student(app: AppHandle, id: String, pin: Option<String>) -> Result<SessionState> {
    let pin_hash = {
        let st = state(&app);
        st.attempts.lock().unwrap().check(&id)?;
        let profiles = st.profiles.lock().unwrap();
        profiles.student(&id).ok_or_else(|| Error::msg("That student profile no longer exists."))?.pin_hash.clone()
    };
    if let Some(hash) = pin_hash {
        let ok = match pin {
            Some(pin) => verify_secret(pin, hash).await,
            None => false,
        };
        if !ok {
            state(&app).attempts.lock().unwrap().fail(&id);
            return Err(Error::msg("That PIN isn't right."));
        }
    }
    state(&app).attempts.lock().unwrap().clear(&id);
    set_session(&app, Session::Student { id });
    Ok(session_state(&state(&app)))
}

#[tauri::command]
async fn sign_in_admin(app: AppHandle, password: String) -> Result<SessionState> {
    let hash = {
        let st = state(&app);
        st.attempts.lock().unwrap().check("admin")?;
        let profiles = st.profiles.lock().unwrap();
        profiles.admin.as_ref().ok_or_else(|| Error::msg("Brainbox isn't set up yet."))?.password_hash.clone()
    };
    if !verify_secret(password, hash).await {
        state(&app).attempts.lock().unwrap().fail("admin");
        return Err(Error::msg("That password isn't right."));
    }
    state(&app).attempts.lock().unwrap().clear("admin");
    set_session(&app, Session::Admin { last_active: std::time::Instant::now() });
    Ok(session_state(&state(&app)))
}

#[tauri::command]
fn sign_out(app: AppHandle) {
    set_session(&app, Session::None);
}

/// The admin is still active (sent by the UI, throttled, on input).
#[tauri::command]
fn touch_admin(app: AppHandle) -> Result<()> {
    state(&app).require_admin(&app)
}

#[tauri::command]
fn add_student(app: AppHandle, student: NewStudent) -> Result<StudentView> {
    let st = state(&app);
    st.require_admin(&app)?;
    st.update_profiles(&app, |p| p.add_student(student))
}

#[tauri::command]
fn update_student(app: AppHandle, id: String, student: NewStudent) -> Result<()> {
    let st = state(&app);
    st.require_admin(&app)?;
    st.update_profiles(&app, |p| p.update_student(&id, student))
}

/// Set (`Some`) or clear (`None`) a student's PIN.
#[tauri::command]
async fn set_student_pin(app: AppHandle, id: String, pin: Option<String>) -> Result<()> {
    state(&app).require_admin(&app)?;
    let hash = match pin {
        Some(pin) => {
            profiles::validate_pin(&pin)?;
            Some(hash_secret(pin).await?)
        }
        None => None,
    };
    state(&app).update_profiles(&app, |p| p.set_student_pin(&id, hash))?;
    state(&app).attempts.lock().unwrap().clear(&id);
    Ok(())
}

#[tauri::command]
fn remove_student(app: AppHandle, id: String) -> Result<()> {
    let st = state(&app);
    st.require_admin(&app)?;
    st.update_profiles(&app, |p| p.remove_student(&id))?;
    st.update_assignments(&app, |a| {
        a.remove_student(&id);
        Ok(())
    })?;
    st.progress.lock().unwrap().remove(&id);
    remove_if_exists(&st.paths.progress_file(&id))?;
    let _ = app.emit("progress://changed", ());
    Ok(())
}

// ---------------------------------------------------------------- assignments

/// Assignments the signed-in user may see: everyone's for an admin, their
/// own for a student, none otherwise. Doesn't count as admin activity.
#[tauri::command]
fn get_assignments(app: AppHandle) -> std::collections::BTreeMap<String, Vec<Assignment>> {
    let st = state(&app);
    let timeout = lock_timeout(&st);
    let mut session = st.session.lock().unwrap();
    session.expire_if_idle(timeout);
    let all = st.assignments.lock().unwrap();
    match &*session {
        Session::Admin { .. } => all.students.clone(),
        Session::Student { id } => [(id.clone(), all.for_student(id).to_vec())].into_iter().collect(),
        Session::None => Default::default(),
    }
}

/// Assign every module in `module_ids` to every student in `student_ids`.
/// Returns how many assignments were new.
#[tauri::command]
fn assign_modules(app: AppHandle, student_ids: Vec<String>, module_ids: Vec<String>) -> Result<usize> {
    let st = state(&app);
    st.require_admin(&app)?;
    {
        let profiles = st.profiles.lock().unwrap();
        if let Some(bad) = student_ids.iter().find(|id| profiles.student(id).is_none()) {
            return Err(Error::msg(format!("No student with id {bad}.")));
        }
    }
    let items = module_ids
        .iter()
        .map(|key| {
            let (sid, m, url) = st.find_module(key).ok_or_else(|| Error::msg("That module isn't in your catalogs any more. Refresh and try again."))?;
            Ok(Assignment::new(&sid, &m, &url))
        })
        .collect::<Result<Vec<_>>>()?;
    st.update_assignments(&app, |a| Ok(student_ids.iter().map(|s| a.assign(s, items.clone())).sum()))
}

/// The courses the signed-in user may see followed, like
/// [`get_assignments`]. Doesn't count as admin activity.
#[tauri::command]
fn get_follows(app: AppHandle) -> std::collections::BTreeMap<String, Vec<Follow>> {
    let st = state(&app);
    let timeout = lock_timeout(&st);
    let mut session = st.session.lock().unwrap();
    session.expire_if_idle(timeout);
    let all = st.assignments.lock().unwrap();
    match &*session {
        Session::Admin { .. } => all.follows.clone(),
        Session::Student { id } => [(id.clone(), all.follows_of(id).to_vec())].into_iter().collect(),
        Session::None => Default::default(),
    }
}

/// Have students follow a course: assign all its modules now, and new ones
/// as its catalog adds them. Returns how many assignments were new.
#[tauri::command]
fn follow_course(app: AppHandle, student_ids: Vec<String>, course_id: String) -> Result<usize> {
    let st = state(&app);
    st.require_admin(&app)?;
    {
        let profiles = st.profiles.lock().unwrap();
        if let Some(bad) = student_ids.iter().find(|id| profiles.student(id).is_none()) {
            return Err(Error::msg(format!("No student with id {bad}.")));
        }
    }
    let (sid, c, ms, url) = st.find_course(&course_id).ok_or_else(|| Error::msg("That course isn't in your catalogs any more. Refresh and try again."))?;
    let items: Vec<Assignment> = ms.iter().map(|m| Assignment::new(&sid, m, &url)).collect();
    let seen: Vec<String> = items.iter().map(|a| a.id.clone()).collect();
    st.update_assignments(&app, |a| {
        Ok(student_ids
            .iter()
            .map(|s| {
                a.follow(s, Follow::new(&sid, &c.id, &c.title, &url, seen.clone()));
                a.assign(s, items.clone())
            })
            .sum())
    })
}

/// Stop students following a course. Its modules stay assigned.
#[tauri::command]
fn unfollow_course(app: AppHandle, student_ids: Vec<String>, course_id: String) -> Result<()> {
    let st = state(&app);
    st.require_admin(&app)?;
    st.update_assignments(&app, |a| {
        for s in &student_ids {
            a.unfollow(s, &course_id);
        }
        Ok(())
    })
}

#[tauri::command]
fn unassign_modules(app: AppHandle, student_ids: Vec<String>, module_ids: Vec<String>) -> Result<()> {
    let st = state(&app);
    st.require_admin(&app)?;
    st.update_assignments(&app, |a| {
        for s in &student_ids {
            a.unassign(s, &module_ids);
        }
        Ok(())
    })
}

#[tauri::command]
async fn change_admin_password(app: AppHandle, current: String, password: String) -> Result<()> {
    state(&app).require_admin(&app)?;
    profiles::validate_password(&password)?;
    let hash = state(&app).profiles.lock().unwrap().admin.as_ref().map(|a| a.password_hash.clone()).unwrap_or_default();
    if !verify_secret(current, hash).await {
        return Err(Error::msg("The current password isn't right."));
    }
    let new_hash = hash_secret(password).await?;
    state(&app).update_profiles(&app, |p| p.set_admin_password(new_hash))
}

#[tauri::command]
fn set_admin_lock_minutes(app: AppHandle, minutes: u32) -> Result<()> {
    let st = state(&app);
    st.require_admin(&app)?;
    st.update_profiles(&app, |p| p.set_lock_minutes(minutes))
}

fn remove_if_exists(path: &std::path::Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Recovery for a lost admin password: erase every profile, all
/// assignments and all progress, so Brainbox can be set up again.
/// Catalogs and the module cache are kept. Deliberately needs no password;
/// `confirm` must be "RESET" so it can't happen by accident.
#[tauri::command]
fn reset_local_data(app: AppHandle, confirm: String) -> Result<()> {
    if confirm.trim() != "RESET" {
        return Err(Error::msg("Type RESET to confirm."));
    }
    let st = state(&app);
    {
        let mut profiles = st.profiles.lock().unwrap();
        let mut assignments = st.assignments.lock().unwrap();
        let mut progress = st.progress.lock().unwrap();
        // Profile-scoped data first, the profiles themselves last: if this
        // fails partway, the admin password still works.
        match std::fs::remove_dir_all(&st.paths.progress_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => progress.clear(),
        }
        remove_if_exists(&st.paths.assignments_file)?;
        *assignments = Assignments::default();
        remove_if_exists(&st.paths.profiles_file)?;
        *profiles = ProfileStore::default();
    }
    *st.attempts.lock().unwrap() = Default::default();
    log::warn!("local profiles were reset");
    let _ = app.emit("profiles://changed", ());
    let _ = app.emit("assignments://changed", ());
    let _ = app.emit("progress://changed", ());
    set_session(&app, Session::None);
    Ok(())
}

// ---------------------------------------------------------------- backup & restore

/// Save everything local (profiles, assignments, progress, catalogs,
/// settings) to a file in Downloads. Returns its path.
#[tauri::command]
fn export_backup(app: AppHandle) -> Result<String> {
    let st = state(&app);
    st.require_admin(&app)?;
    let b = backup::Backup::new(
        &app.package_info().version.to_string(),
        &st.profiles.lock().unwrap(),
        &st.assignments.lock().unwrap(),
        &st.progress.lock().unwrap(),
        &st.sources.lock().unwrap(),
        &st.settings.lock().unwrap(),
    );
    let dir = app.path().download_dir().unwrap_or_else(|_| st.paths.data.clone());
    let path = dir.join(format!("brainbox-backup-{}.json", util::ymd(util::now())));
    write_atomic(&path, &serde_json::to_vec_pretty(&b)?)?;
    let _ = app.opener().reveal_item_in_dir(&path);
    log::info!("backup exported to {}", path.display());
    Ok(path.display().to_string())
}

/// What a backup file holds, before restoring it.
#[tauri::command]
fn inspect_backup(contents: String) -> Result<backup::Summary> {
    Ok(backup::Backup::parse(contents.as_bytes())?.summary())
}

/// Replace everything local with a backup. Like `reset_local_data` this is
/// a recovery path (the admin password may be lost), so it needs no
/// password, only `confirm` = "RESTORE". Afterwards nobody is signed in.
#[tauri::command]
fn restore_backup(app: AppHandle, contents: String, confirm: String) -> Result<backup::Summary> {
    if confirm.trim() != "RESTORE" {
        return Err(Error::msg("Type RESTORE to confirm."));
    }
    let b = backup::Backup::parse(contents.as_bytes())?;
    let st = state(&app);
    let (sources, assignments, progress) = b.plan(&st.sources.lock().unwrap())?;
    {
        let mut cur_sources = st.sources.lock().unwrap();
        let mut cur_profiles = st.profiles.lock().unwrap();
        let mut cur_assignments = st.assignments.lock().unwrap();
        let mut cur_progress = st.progress.lock().unwrap();
        let mut cur_settings = st.settings.lock().unwrap();
        sources.save(&st.paths.sources_file)?;
        b.settings.save(&st.paths.settings_file)?;
        match std::fs::remove_dir_all(&st.paths.progress_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        for (id, p) in &progress {
            p.save(&st.paths.progress_file(id))?;
        }
        assignments.save(&st.paths.assignments_file)?;
        // Profiles last: until they're written, the old admin password works.
        b.profiles.save(&st.paths.profiles_file)?;
        *cur_sources = sources;
        *cur_settings = b.settings.clone();
        *cur_progress = progress;
        *cur_assignments = assignments;
        *cur_profiles = b.profiles.clone();
    }
    *st.attempts.lock().unwrap() = Default::default();
    log::warn!("restored a backup from {} (unix time)", b.created_at);
    for ev in ["profiles://changed", "assignments://changed", "progress://changed"] {
        let _ = app.emit(ev, ());
    }
    set_session(&app, Session::None);
    let h = app.clone();
    tauri::async_runtime::spawn(async move { catalogs::refresh(&h, None).await });
    Ok(b.summary())
}

// ---------------------------------------------------------------- module player

/// Everything the player needs to show a module.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModuleContent {
    module: module::ModuleView,
    /// Where the module's files are served (`bbmod://…/`).
    base: String,
    /// What to load: the entry under `base`, or the web address of a remote
    /// video or an external module.
    src: String,
    /// Articles: sanitised HTML.
    html: Option<String>,
    /// Quizzes: the questions, without answers.
    quiz: Option<quiz::QuizView>,
}

/// An admin may open any module; a student only their own assignments.
fn check_can_open(app: &AppHandle, id: &str) -> Result<()> {
    let st = state(app);
    let student = match &*st.session.lock().unwrap() {
        Session::Student { id } => Some(id.clone()),
        _ => None,
    };
    match student {
        Some(sid) if st.assignments.lock().unwrap().for_student(&sid).iter().any(|a| a.id == id) => Ok(()),
        Some(_) => Err(Error::msg("This module isn't assigned to you.")),
        None => st.require_admin(app),
    }
}

/// A module of a loaded catalog, the catalog's location, and its source id.
fn open_module(app: &AppHandle, id: &str) -> Result<(module::Module, location::Location, String)> {
    let st = state(app);
    let (m, base) = st.module_and_base(id).ok_or_else(|| Error::msg("This module isn't available right now. Its catalog may be offline or turned off."))?;
    let source_id = util::split_key(id).map(|(s, _)| s.to_string()).unwrap_or_default();
    Ok((m, base, source_id))
}

async fn load_quiz(app: &AppHandle, entry: &location::Location) -> Result<quiz::Quiz> {
    let bytes = content::fetch_cached(&state(app), entry).await.map_err(|e| Error::msg(format!("Couldn't load this quiz: {e}")))?;
    quiz::parse(&bytes)
}

/// Load a module for the player: an admin previewing anything, or a
/// student opening one of their assignments.
#[tauri::command]
async fn load_module(app: AppHandle, id: String) -> Result<ModuleContent> {
    selfupdate::require_current(&app)?;
    check_can_open(&app, &id)?;
    let (m, base_loc, source_id) = open_module(&app, &id)?;
    let view = module::ModuleView::from_module(&m, Some(&base_loc), &source_id);
    let base = content::module_base(&source_id, &m.id);
    let content::ModuleFiles { entry, entry_name: name, .. } = content::module_files(&app, &id, &source_id, &m, &base_loc).await?;
    let src = match (m.kind, &entry) {
        (module::ModuleKind::External, _) | (module::ModuleKind::Video, location::Location::Remote(_)) => entry.display(),
        _ => format!("{base}{name}"),
    };
    let html = if m.kind == module::ModuleKind::Article {
        let bytes = content::fetch_cached(&state(&app), &entry)
            .await
            .map_err(|e| Error::msg(format!("Couldn't load this article: {e}")))?;
        Some(content::prepare_article(&bytes, &name, &base)?)
    } else {
        None
    };
    let quiz = match m.kind {
        module::ModuleKind::Quiz => Some(load_quiz(&app, &entry).await?.view()),
        _ => None,
    };
    Ok(ModuleContent { module: view, base, src, html, quiz })
}

/// Score a quiz attempt. `responses`: question id -> choice index, list of
/// indices, or text.
#[tauri::command]
async fn submit_quiz(app: AppHandle, id: String, responses: HashMap<String, serde_json::Value>) -> Result<quiz::QuizResult> {
    check_can_open(&app, &id)?;
    let (m, base, source_id) = open_module(&app, &id)?;
    if m.kind != module::ModuleKind::Quiz {
        return Err(Error::msg("This module isn't a quiz."));
    }
    let entry = content::module_files(&app, &id, &source_id, &m, &base).await?.entry;
    let result = load_quiz(&app, &entry).await?.score(&responses);
    record(&app, &id, &m, progress::Report::Finished { score: Some(result.score) })?;
    Ok(result)
}

/// An admin grading a student's printable: `score` 0-1 (or none to accept
/// it as done), with an optional note for the student.
#[tauri::command]
fn grade_module(app: AppHandle, student_id: String, id: String, score: Option<f32>, note: Option<String>) -> Result<progress::ModuleProgress> {
    let st = state(&app);
    st.require_admin(&app)?;
    if st.profiles.lock().unwrap().student(&student_id).is_none() {
        return Err(Error::msg("That student doesn't exist any more."));
    }
    let (m, _, _) = open_module(&app, &id)?;
    let catalog_url = st.find_module(&id).map(|(_, _, url)| url).unwrap_or_default();
    let subject = progress::Subject { key: &id, module: &m, catalog_url: &catalog_url };
    let out = st.update_progress(&app, &student_id, |p| p.grade(&subject, score, note).cloned())?;
    sync::spawn(&app);
    Ok(out)
}

/// Open a printable (or, for an admin, its answer key) in the system's
/// viewer to print. Remote files are copied into the cache first, so this
/// works offline once opened.
#[tauri::command]
async fn open_printable(app: AppHandle, id: String, answer_key: bool) -> Result<()> {
    if answer_key {
        state(&app).require_admin(&app)?;
    } else {
        check_can_open(&app, &id)?;
    }
    let (m, base, source_id) = open_module(&app, &id)?;
    if m.kind != module::ModuleKind::Printable {
        return Err(Error::msg("This module isn't a printable."));
    }
    let rel = if answer_key { m.answer_key.clone().ok_or_else(|| Error::msg("This printable has no answer key."))? } else { m.entry.clone() };
    let file = match m.package {
        Some(_) => {
            let root = content::module_files(&app, &id, &source_id, &m, &base).await?.root;
            content::resolve_in(&root, rel.trim())?
        }
        None => Location::parse(rel.trim(), Some(&base))?,
    };
    let path = match &file {
        Location::Local(p) => p.clone(),
        Location::Remote(u) => {
            let st = state(&app);
            let bytes = content::fetch_cached(&st, &file).await.map_err(|e| Error::msg(format!("Couldn't get the file: {e}")))?;
            let name = u.path_segments().and_then(|mut s| s.next_back()).filter(|n| !n.is_empty()).unwrap_or("printable.pdf");
            let name: String = percent_encoding::percent_decode_str(name).decode_utf8_lossy().chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '_' }).collect();
            let dir = st.paths.cache.join("printables").join(&source_id).join(&m.id);
            let p = dir.join(if answer_key { format!("answer-key-{name}") } else { name });
            util::write_atomic(&p, &bytes)?;
            p
        }
    };
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if !module::PRINTABLE_EXTS.contains(&ext.as_str()) {
        return Err(Error::msg("This file type can't be opened."));
    }
    app.opener().open_path(path.display().to_string(), None::<&str>).map_err(|e| Error::msg(format!("Couldn't open the file: {e}")))
}

/// Record a report for the signed-in student. Admin previews aren't
/// recorded (returns `None`).
fn record(app: &AppHandle, id: &str, m: &module::Module, report: progress::Report) -> Result<Option<progress::ModuleProgress>> {
    let st = state(app);
    let student = match &*st.session.lock().unwrap() {
        Session::Student { id } => id.clone(),
        _ => return Ok(None),
    };
    let catalog_url = st.find_module(id).map(|(_, _, url)| url).unwrap_or_default();
    let subject = progress::Subject { key: id, module: m, catalog_url: &catalog_url };
    let out = st.record_progress(app, &student, &subject, report)?;
    sync::spawn(app);
    Ok(Some(out))
}

/// The player reporting what happened (see `progress::Report`).
#[tauri::command]
fn record_progress(app: AppHandle, id: String, report: progress::Report) -> Result<Option<progress::ModuleProgress>> {
    check_can_open(&app, &id)?;
    let (m, _, _) = open_module(&app, &id)?;
    record(&app, &id, &m, report)
}

// ---------------------------------------------------------------- packages

/// Each loaded package module's state (downloaded, downloading, failed,
/// missing), for an admin. Doesn't count as admin activity.
#[tauri::command]
async fn get_package_status(app: AppHandle) -> HashMap<String, packages::Status> {
    if !is_admin_quietly(&app) {
        return HashMap::new();
    }
    tauri::async_runtime::spawn_blocking(move || packages::all_status(&app)).await.unwrap_or_default()
}

/// Start downloading a module's package now.
#[tauri::command]
fn download_package(app: AppHandle, id: String) -> Result<()> {
    state(&app).require_admin(&app)?;
    packages::download_now(&app, &id)
}

/// How much space packages use, and how much is unused.
#[tauri::command]
async fn package_storage(app: AppHandle) -> Result<packages::Storage> {
    state(&app).require_admin(&app)?;
    tauri::async_runtime::spawn_blocking(move || packages::prune(&app, true)).await.map_err(|e| Error::msg(e.to_string()))
}

/// Remove unused package copies. Returns what's left.
#[tauri::command]
async fn clean_packages(app: AppHandle) -> Result<packages::Storage> {
    state(&app).require_admin(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        packages::prune(&app, false);
        packages::prune(&app, true)
    })
    .await
    .map_err(|e| Error::msg(e.to_string()))
}

/// Whether admin mode is unlocked, without counting as activity.
fn is_admin_quietly(app: &AppHandle) -> bool {
    let st = state(app);
    let timeout = lock_timeout(&st);
    let mut session = st.session.lock().unwrap();
    session.expire_if_idle(timeout);
    matches!(*session, Session::Admin { .. })
}

/// Progress the signed-in user may see (student id -> module key ->
/// progress): everyone's for an admin, their own for a student.
#[tauri::command]
fn get_progress(app: AppHandle) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, progress::ModuleProgress>> {
    let st = state(&app);
    let timeout = lock_timeout(&st);
    let mut session = st.session.lock().unwrap();
    session.expire_if_idle(timeout);
    let all = st.progress.lock().unwrap();
    let pick = |id: &String| (id.clone(), all.get(id).map(|p| p.modules.clone()).unwrap_or_default());
    match &*session {
        Session::Admin { .. } => all.keys().map(pick).collect(),
        Session::Student { id } => [pick(id)].into_iter().collect(),
        Session::None => Default::default(),
    }
}

// ---------------------------------------------------------------- app settings

#[tauri::command]
fn get_settings(app: AppHandle) -> Settings {
    state(&app).settings.lock().unwrap().clone()
}

#[tauri::command]
fn set_settings(app: AppHandle, settings: Settings) -> Result<()> {
    let st = state(&app);
    st.require_admin(&app)?;
    settings.save(&st.paths.settings_file)?;
    let enable_launcher = settings.auto_update_launcher;
    *st.settings.lock().unwrap() = settings;
    if enable_launcher && selfupdate::status(&app).phase == selfupdate::Phase::Available {
        spawn_launcher_check(&app);
    }
    Ok(())
}

// ---------------------------------------------------------------- progress sharing

#[tauri::command]
fn get_sync_status(app: AppHandle) -> Result<sync::SyncStatus> {
    state(&app).require_admin(&app)?;
    Ok(sync::status(&app))
}

/// Turn progress sharing on (an endpoint URL) or off (`None`).
#[tauri::command]
fn set_sync_endpoint(app: AppHandle, endpoint: Option<String>) -> Result<sync::SyncStatus> {
    let st = state(&app);
    st.require_admin(&app)?;
    let endpoint = endpoint.filter(|e| !e.trim().is_empty()).map(|e| sync::validate_endpoint(&e)).transpose()?;
    {
        let mut settings = st.settings.lock().unwrap();
        let mut next = settings.clone();
        next.sync_endpoint = endpoint.clone();
        next.save(&st.paths.settings_file)?;
        *settings = next;
    }
    *st.sync_status.lock().unwrap() = Default::default();
    log::info!("progress sharing {}", if endpoint.is_some() { "turned on" } else { "turned off" });
    if endpoint.is_some() {
        sync::spawn(&app);
    }
    Ok(sync::status(&app))
}

/// Send pending progress events now.
#[tauri::command]
async fn sync_now(app: AppHandle) -> Result<sync::SyncStatus> {
    state(&app).require_admin(&app)?;
    if state(&app).settings.lock().unwrap().sync_endpoint.is_none() {
        return Err(Error::msg("Progress sharing is off."));
    }
    sync::run(&app).await?;
    Ok(sync::status(&app))
}

// ---------------------------------------------------------------- launcher self-update

fn spawn_launcher_check(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let auto = state(&app).settings.lock().unwrap().auto_update_launcher;
        if let Err(e) = selfupdate::check(&app, auto).await {
            log::warn!("launcher update check failed: {e}");
        }
    });
}

#[tauri::command]
fn get_launcher_update(app: AppHandle) -> selfupdate::Status {
    selfupdate::status(&app)
}

#[tauri::command]
async fn check_launcher_update(app: AppHandle) -> Result<selfupdate::Status> {
    let auto = state(&app).settings.lock().unwrap().auto_update_launcher;
    selfupdate::check(&app, auto).await
}

#[tauri::command]
async fn download_launcher_update(app: AppHandle) -> Result<selfupdate::Status> {
    selfupdate::download(&app).await?;
    Ok(selfupdate::status(&app))
}

#[tauri::command]
fn restart_to_update(app: AppHandle) -> Result<()> {
    selfupdate::apply_and_restart(&app)
}


#[tauri::command]
fn open_path(app: AppHandle, which: String) -> Result<()> {
    let st = state(&app);
    let path = match which.as_str() {
        "data" => st.paths.data.clone(),
        "logs" => support::log_dir(&app).ok_or_else(|| Error::msg("No log folder"))?,
        "config" => config::user_config_path(&app)
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .ok_or_else(|| Error::msg("No config directory"))?,
        _ => return Err(Error::msg("unknown location")),
    };
    std::fs::create_dir_all(&path)?;
    app.opener().open_path(path.display().to_string(), None::<&str>).map_err(|e| Error::msg(e.to_string()))
}


/// Everything useful for a bug report, as plain text.
#[tauri::command]
fn get_diagnostics(app: AppHandle) -> String {
    support::diagnostics(&app)
}

/// Errors from the UI go to the log file too.
#[tauri::command]
fn log_ui(level: String, message: String) {
    let message: String = message.chars().take(2000).collect();
    match level.as_str() {
        "error" => log::error!(target: "ui", "{message}"),
        "warn" => log::warn!(target: "ui", "{message}"),
        _ => log::info!(target: "ui", "{message}"),
    }
}

#[tauri::command]
fn open_url(app: AppHandle, url: String) -> Result<()> {
    if url.trim().get(..7).is_some_and(|s| s.eq_ignore_ascii_case("mailto:")) {
        return app.opener().open_url(url.trim(), None::<&str>).map_err(|e| Error::msg(e.to_string()));
    }
    match Location::parse(&url, None)? {
        Location::Remote(u) => app.opener().open_url(u.as_str(), None::<&str>).map_err(|e| Error::msg(e.to_string())),
        Location::Local(_) => Err(Error::msg("Only web links can be opened")),
    }
}

/// Re-read launcher.json (e.g. after the user edited it) and refresh.
#[tauri::command]
async fn reload_config(app: AppHandle) -> Result<()> {
    state(&app).require_admin(&app)?;
    let loaded = config::load(&app);
    let st = state(&app);
    {
        let mut list = st.sources.lock().unwrap();
        sync_config_source(&st.paths, &mut list, &loaded);
    }
    *st.config.write().unwrap() = loaded;
    st.catalogs.write().unwrap().clear();
    st.catalogs_loaded.store(false, std::sync::atomic::Ordering::Relaxed);
    selfupdate::reset(&app);
    spawn_launcher_check(&app);
    let _ = app.emit("config://changed", ());
    Ok(())
}

// ---------------------------------------------------------------- setup

/// Point the pinned source at launcher.json's catalog (adding it on first
/// run), dropping its cache if the URL changed. Saves the list if needed.
fn sync_config_source(paths: &Paths, list: &mut SourceList, cfg: &config::LoadedConfig) {
    let url = match cfg.catalog_location() {
        Some(Ok(l)) => Some(l.display()),
        Some(Err(e)) => {
            log::warn!("invalid catalogUrl in {}: {e}", cfg.source);
            None
        }
        None => None,
    };
    let (changed, stale) = list.sync_config(url.as_deref());
    if let Some(id) = stale {
        let _ = std::fs::remove_file(paths.source_cache(&id));
    }
    if changed {
        if let Err(e) = list.save(&paths.sources_file) {
            log::warn!("couldn't save sources.json: {e}");
        }
    }
}


/// Every `progress/<studentId>.json`.
fn load_progress(dir: &std::path::Path) -> std::collections::BTreeMap<String, progress::StudentProgress> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let id = name.strip_suffix(".json")?.to_string();
            Some((id, progress::StudentProgress::load(&e.path())))
        })
        .collect()
}

fn init_state(app: &AppHandle) -> Result<AppState> {
    let data = app.path().app_data_dir()?;
    let paths = Paths {
        cache: data.join("cache"),
        sources_file: data.join("sources.json"),
        settings_file: data.join(settings::FILE_NAME),
        profiles_file: data.join(profiles::FILE_NAME),
        assignments_file: data.join(assignments::FILE_NAME),
        progress_dir: data.join(progress::DIR),
        data,
    };
    for d in [&paths.data, &paths.cache] {
        std::fs::create_dir_all(d)?;
    }

    let client = reqwest::Client::builder()
        .user_agent(concat!("Brainbox/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .build()?;

    let config = config::load(app);
    let updater = selfupdate::Updater::new(app.package_info().version.to_string(), config.update_location().is_some());
    // A previously downloaded update is re-fetched if still relevant.
    let _ = std::fs::remove_dir_all(paths.data.join("launcher-update"));

    let mut sources = SourceList::load(&paths.sources_file);
    sync_config_source(&paths, &mut sources, &config);
    let settings = Settings::load(&paths.settings_file);
    let profiles = ProfileStore::load(&paths.profiles_file);
    let assignments = Assignments::load(&paths.assignments_file);
    let progress = load_progress(&paths.progress_dir);

    Ok(AppState {
        config: RwLock::new(config),
        client,
        settings: Mutex::new(settings),
        sources: Mutex::new(sources),
        catalogs: RwLock::new(HashMap::new()),
        catalogs_loaded: Default::default(),
        pending_links: Mutex::new(Vec::new()),
        paths,
        refresh_lock: tokio::sync::Mutex::new(()),
        updater: Mutex::new(updater),
        update_lock: tokio::sync::Mutex::new(()),
        profiles: Mutex::new(profiles),
        session: Mutex::new(Session::None),
        attempts: Mutex::new(Default::default()),
        assignments: Mutex::new(assignments),
        progress: Mutex::new(progress),
        sync_status: Mutex::new(Default::default()),
        sync_lock: tokio::sync::Mutex::new(()),
    })
}

/// Register the `brainbox://` scheme where the installer doesn't: the portable
/// Windows build (installers register it too, harmlessly) and AppImages.
/// .deb/.rpm and macOS bundles declare it at build time. Debug builds don't
/// touch the system unless BRAINBOX_REGISTER_PROTOCOL=1.
#[cfg(any(windows, target_os = "linux"))]
fn register_protocol(app: &AppHandle) {
    use tauri_plugin_deep_link::DeepLinkExt;
    // `Env::appimage` only exists on Linux.
    #[cfg(windows)]
    let self_register = true;
    #[cfg(target_os = "linux")]
    let self_register = app.env().appimage.is_some();
    let wanted = if cfg!(debug_assertions) {
        std::env::var("BRAINBOX_REGISTER_PROTOCOL").as_deref() == Ok("1")
    } else {
        self_register
    };
    if wanted {
        if let Err(e) = app.deep_link().register_all() {
            log::warn!("couldn't register the {}:// link handler: {e}", catalogs::PROTOCOL);
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // Must be the first plugin: a second launch (e.g. clicking a brainbox://
    // link while the launcher is open) hands its arguments to this instance,
    // which the deep-link feature turns into an open-url event.
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        // A branded single-catalog launcher doesn't answer brainbox:// links.
        if catalogs::has_link_arg(&args) && !catalogs::accepts_links(app) {
            return;
        }
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
    }));
    builder
        .plugin(support::log_plugin())
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .register_asynchronous_uri_scheme_protocol(content::SCHEME, |ctx, req, responder| content::handle(ctx.app_handle(), req, responder))
        .on_window_event(|window, event| {
            // Closing the main window quits (no other window outlives it).
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
        })
        .setup(|app| {
            let handle = app.handle().clone();
            let st = init_state(&handle)?;
            let title = st.config.read().unwrap().config.name.clone();
            log::info!(
                "{title} {} starting on {} {}, config: {}",
                app.package_info().version,
                std::env::consts::OS,
                std::env::consts::ARCH,
                st.config.read().unwrap().source
            );
            app.manage(st);
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_title(&title);
            }
            spawn_launcher_check(&handle);

            // brainbox://add links: the one we were started with, and any that
            // arrive later (forwarded by the single-instance plugin, or sent
            // by macOS to the running app). Branded single-catalog launchers
            // neither register the scheme nor act on it.
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                #[cfg(any(windows, target_os = "linux"))]
                if catalogs::accepts_links(&handle) {
                    register_protocol(&handle);
                }
                if let Ok(Some(urls)) = handle.deep_link().get_current() {
                    catalogs::handle_links(&handle, &urls);
                }
                let h = handle.clone();
                handle.deep_link().on_open_url(move |ev| catalogs::handle_links(&h, &ev.urls()));
            }

            // Progress sharing: send anything pending now and every few
            // minutes (it also runs after each progress change).
            {
                let h = handle.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        let _ = sync::run(&h).await;
                        tokio::time::sleep(sync::INTERVAL).await;
                    }
                });
            }

            // Periodically re-check every catalog (and Brainbox itself) so
            // updates arrive while open.
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(REFRESH_INTERVAL).await;
                    catalogs::refresh(&handle, None).await;
                    spawn_launcher_check(&handle);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            get_catalog,
            preview_source,
            add_source,
            import_sources,
            remove_source,
            set_source_enabled,
            export_sources,
            take_pending_links,
            get_news,
            get_settings,
            set_settings,
            open_path,
            open_url,
            reload_config,
            get_launcher_update,
            check_launcher_update,
            download_launcher_update,
            restart_to_update,
            get_diagnostics,
            log_ui,
            get_session,
            complete_onboarding,
            sign_in_student,
            sign_in_admin,
            sign_out,
            touch_admin,
            add_student,
            update_student,
            set_student_pin,
            remove_student,
            change_admin_password,
            set_admin_lock_minutes,
            reset_local_data,
            export_backup,
            inspect_backup,
            restore_backup,
            get_sync_status,
            set_sync_endpoint,
            sync_now,
            get_assignments,
            assign_modules,
            unassign_modules,
            get_follows,
            grade_module,
            open_printable,
            get_package_status,
            download_package,
            package_storage,
            clean_packages,
            follow_course,
            unfollow_course,
            load_module,
            submit_quiz,
            record_progress,
            get_progress,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Brainbox")
        .run(|app, event| {
            // A downloaded launcher update is installed when the app closes.
            if let RunEvent::Exit = event {
                selfupdate::apply_on_exit(app);
            }
        });
}
