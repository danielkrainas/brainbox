use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool as Flag;
use std::sync::{Mutex, RwLock};

use tauri::{AppHandle, Emitter, Manager};

use crate::assignments::Assignments;
use crate::catalog::Catalog;
use crate::module::Module;
use crate::config::LoadedConfig;
use crate::error::Result;
use crate::util::split_key;
use crate::location::Location;
use crate::profiles::ProfileStore;
use crate::progress::{ModuleProgress, Report, StudentProgress, Subject};
use crate::selfupdate::Updater;
use crate::session::{Attempts, Session};
use crate::settings::Settings;
use crate::sources::SourceList;

pub struct Paths {
    pub data: PathBuf,
    pub cache: PathBuf,
    pub sources_file: PathBuf,
    pub settings_file: PathBuf,
    /// Admin password + student profiles (see `profiles`).
    pub profiles_file: PathBuf,
    /// Which modules each student is assigned (see `assignments`).
    pub assignments_file: PathBuf,
    /// `<studentId>.json` per student (see `progress`).
    pub progress_dir: PathBuf,
}

impl Paths {
    pub fn progress_file(&self, student_id: &str) -> PathBuf {
        self.progress_dir.join(format!("{student_id}.json"))
    }

    /// The cached copy of a source's catalog.
    pub fn source_cache(&self, source_id: &str) -> PathBuf {
        self.cache.join("sources").join(format!("{source_id}.json"))
    }
}

/// The loaded state of one enabled source.
pub struct CatalogState {
    /// `None` if it has never loaded (and there's no cached copy).
    pub catalog: Option<Catalog>,
    pub location: Location,
    pub fetched_at: Option<u64>,
    /// Showing the cached copy because the last refresh failed.
    pub offline: bool,
    pub error: Option<String>,
}

pub struct AppState {
    pub config: RwLock<LoadedConfig>,
    pub client: reqwest::Client,
    pub paths: Paths,
    pub settings: Mutex<Settings>,
    pub sources: Mutex<SourceList>,
    /// Loaded catalogs of the enabled sources, by source id.
    pub catalogs: RwLock<HashMap<String, CatalogState>>,
    /// Set once the first refresh has run.
    pub catalogs_loaded: Flag,
    /// `brainbox://` links received before the UI was ready to show them.
    pub pending_links: Mutex<Vec<crate::catalogs::AddRequest>>,
    /// Serialises catalog refreshes so periodic + manual refreshes don't race.
    pub refresh_lock: tokio::sync::Mutex<()>,
    pub updater: Mutex<Updater>,
    /// Serialises launcher update checks/downloads.
    pub update_lock: tokio::sync::Mutex<()>,
    pub profiles: Mutex<ProfileStore>,
    /// Who is signed in (memory only; every launch starts at the chooser).
    pub session: Mutex<Session>,
    pub attempts: Mutex<Attempts>,
    pub assignments: Mutex<Assignments>,
    /// Progress of every student, by student id.
    pub progress: Mutex<std::collections::BTreeMap<String, StudentProgress>>,
    /// Progress sharing: last outcome, and one sync at a time.
    pub sync_status: Mutex<crate::sync::SyncStatus>,
    pub sync_lock: tokio::sync::Mutex<()>,
}

impl AppState {
    /// Mutate the profile store, persist it, and notify the UI. The change
    /// is only kept in memory if it saved.
    pub fn update_profiles<T>(&self, app: &AppHandle, f: impl FnOnce(&mut ProfileStore) -> Result<T>) -> Result<T> {
        let mut store = self.profiles.lock().unwrap();
        let mut next = store.clone();
        let out = f(&mut next)?;
        next.save(&self.paths.profiles_file)?;
        *store = next;
        drop(store);
        let _ = app.emit("profiles://changed", ());
        Ok(out)
    }

    /// Mutate assignments, persist them, and notify the UI. The change is
    /// only kept in memory if it saved.
    pub fn update_assignments<T>(&self, app: &AppHandle, f: impl FnOnce(&mut Assignments) -> Result<T>) -> Result<T> {
        let mut store = self.assignments.lock().unwrap();
        let mut next = store.clone();
        let out = f(&mut next)?;
        next.save(&self.paths.assignments_file)?;
        *store = next;
        drop(store);
        let _ = app.emit("assignments://changed", ());
        crate::packages::prefetch_assigned(app);
        Ok(out)
    }

    /// Record what happened in a module for a student, persist it, and
    /// notify the UI.
    pub fn record_progress(&self, app: &AppHandle, student_id: &str, s: &Subject, report: Report) -> Result<ModuleProgress> {
        self.update_progress(app, student_id, |p| p.apply(s, report).cloned())
    }

    /// Change a student's progress, persist it, and notify the UI.
    pub fn update_progress(
        &self,
        app: &AppHandle,
        student_id: &str,
        f: impl FnOnce(&mut crate::progress::StudentProgress) -> Result<ModuleProgress>,
    ) -> Result<ModuleProgress> {
        let mut all = self.progress.lock().unwrap();
        let mut mine = all.get(student_id).cloned().unwrap_or_default();
        let out = f(&mut mine)?;
        mine.save(&self.paths.progress_file(student_id))?;
        all.insert(student_id.to_string(), mine);
        drop(all);
        let _ = app.emit("progress://changed", ());
        Ok(out)
    }

    /// A module by key (`<sourceId>:<moduleId>`) from an enabled catalog,
    /// with that catalog's URL.
    pub fn find_module(&self, key: &str) -> Option<(String, Module, String)> {
        let (source_id, module_id) = split_key(key)?;
        let cats = self.catalogs.read().unwrap();
        let m = cats.get(source_id)?.catalog.as_ref()?.modules.iter().find(|m| m.id == module_id)?.clone();
        let url = self.sources.lock().unwrap().get(source_id)?.url.clone();
        Some((source_id.to_string(), m, url))
    }

    /// A module by key, with the location its catalog was loaded from (what
    /// its relative URLs resolve against).
    pub fn module_and_base(&self, key: &str) -> Option<(Module, Location)> {
        let (source_id, module_id) = split_key(key)?;
        let cats = self.catalogs.read().unwrap();
        let cs = cats.get(source_id)?;
        let m = cs.catalog.as_ref()?.modules.iter().find(|m| m.id == module_id)?.clone();
        Some((m, cs.location.clone()))
    }

    /// A course by key (`<sourceId>:<courseId>`) from an enabled catalog:
    /// its source id, the course, its modules in order and the catalog URL.
    pub fn find_course(&self, key: &str) -> Option<(String, crate::catalog::Course, Vec<Module>, String)> {
        let (source_id, course_id) = split_key(key)?;
        let cats = self.catalogs.read().unwrap();
        let cat = cats.get(source_id)?.catalog.as_ref()?;
        let c = cat.courses.iter().find(|c| c.id == course_id)?.clone();
        let ms = c.module_ids.iter().filter_map(|id| cat.modules.iter().find(|m| &m.id == id).cloned()).collect();
        let url = self.sources.lock().unwrap().get(source_id)?.url.clone();
        Some((source_id.to_string(), c, ms, url))
    }

    /// Every course of the loaded catalogs, by key.
    pub fn all_courses(&self) -> std::collections::HashMap<String, crate::assignments::CourseInfo> {
        let cats = self.catalogs.read().unwrap();
        cats.iter()
            .filter_map(|(sid, cs)| Some((sid, cs.catalog.as_ref()?)))
            .flat_map(|(sid, c)| {
                c.courses.iter().map(move |co| {
                    let info = crate::assignments::CourseInfo {
                        title: co.title.clone(),
                        modules: co.module_ids.iter().map(|m| crate::module::key(sid, m)).collect(),
                    };
                    (crate::module::key(sid, &co.id), info)
                })
            })
            .collect()
    }

    /// Every module of the loaded catalogs, by key.
    pub fn all_modules(&self) -> std::collections::HashMap<String, Module> {
        let cats = self.catalogs.read().unwrap();
        cats.iter()
            .filter_map(|(sid, cs)| Some((sid, cs.catalog.as_ref()?)))
            .flat_map(|(sid, c)| c.modules.iter().map(move |m| (crate::module::key(sid, &m.id), m.clone())))
            .collect()
    }

    /// Fail unless admin mode is unlocked (and not idled out); counts as
    /// admin activity.
    pub fn require_admin(&self, app: &AppHandle) -> Result<()> {
        let minutes = self.profiles.lock().unwrap().settings.admin_lock_minutes;
        let mut session = self.session.lock().unwrap();
        let was_admin = matches!(*session, Session::Admin { .. });
        let res = session.check_admin(std::time::Duration::from_secs(u64::from(minutes) * 60));
        if was_admin && res.is_err() {
            drop(session);
            let _ = app.emit("session://changed", ());
        }
        res
    }

    pub fn save_sources(&self, list: &SourceList) -> Result<()> {
        list.save(&self.paths.sources_file)
    }
}

pub fn state(app: &AppHandle) -> tauri::State<'_, AppState> {
    app.state::<AppState>()
}
