//! Local identity: the admin (parent) password and the student profiles.
//!
//! Everything lives in `profiles.json` in the app data directory; nothing
//! leaves the machine. Secrets (the admin password and student PINs) are
//! stored only as Argon2 hashes (PHC strings).
//!
//! There is deliberately no recovery path other than wiping this file (see
//! `reset_local_data` in lib.rs): a parent who forgets the admin password
//! resets the store and onboards again.

use std::path::Path;

use rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::library::{now, write_atomic};

pub const FILE_NAME: &str = "profiles.json";
const STORE_VERSION: u32 = 1;

pub const MIN_PASSWORD_LEN: usize = 6;
const MAX_ALIAS_LEN: usize = 32;
const MAX_FIRST_NAME_LEN: usize = 40;
const PIN_LEN: std::ops::RangeInclusive<usize> = 4..=8;
const LOCK_MINUTES: std::ops::RangeInclusive<u32> = 1..=240;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileStore {
    #[serde(default = "store_version")]
    pub version: u32,
    /// `None` until first-run onboarding completes.
    #[serde(default)]
    pub admin: Option<Admin>,
    #[serde(default)]
    pub students: Vec<Student>,
    #[serde(default)]
    pub settings: ProfileSettings,
}

fn store_version() -> u32 {
    STORE_VERSION
}

impl Default for ProfileStore {
    fn default() -> Self {
        ProfileStore { version: STORE_VERSION, admin: None, students: vec![], settings: Default::default() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Admin {
    pub password_hash: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Student {
    /// Random UUID. Stable for the life of the profile; it is also the
    /// anonymous id progress events will carry.
    pub id: String,
    /// What the student is called in the app (shown on the chooser).
    pub alias: String,
    #[serde(default)]
    pub first_name: Option<String>,
    #[serde(default)]
    pub pin_hash: Option<String>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSettings {
    /// Admin mode locks after this many minutes without activity.
    #[serde(default = "default_lock_minutes")]
    pub admin_lock_minutes: u32,
}

fn default_lock_minutes() -> u32 {
    10
}

impl Default for ProfileSettings {
    fn default() -> Self {
        ProfileSettings { admin_lock_minutes: default_lock_minutes() }
    }
}

/// A new student, as entered during onboarding or by the admin.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewStudent {
    pub alias: String,
    #[serde(default)]
    pub first_name: Option<String>,
}

// ---------------------------------------------------------------- views

/// What the UI may see: never any hashes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentView {
    pub id: String,
    pub alias: String,
    pub first_name: Option<String>,
    pub has_pin: bool,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesView {
    pub setup_complete: bool,
    pub students: Vec<StudentView>,
    pub admin_lock_minutes: u32,
}

impl ProfileStore {
    pub fn view(&self) -> ProfilesView {
        ProfilesView {
            setup_complete: self.admin.is_some(),
            students: self
                .students
                .iter()
                .map(|s| StudentView {
                    id: s.id.clone(),
                    alias: s.alias.clone(),
                    first_name: s.first_name.clone(),
                    has_pin: s.pin_hash.is_some(),
                    created_at: s.created_at,
                })
                .collect(),
            admin_lock_minutes: self.settings.admin_lock_minutes,
        }
    }
}

// ---------------------------------------------------------------- persistence

impl ProfileStore {
    pub fn load(path: &Path) -> ProfileStore {
        match std::fs::read(path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(store) => store,
                Err(e) => {
                    // Same policy as library.json: keep the unreadable file
                    // for inspection and start over (which means onboarding).
                    log::warn!("{FILE_NAME} is corrupt ({e}); starting fresh");
                    let _ = std::fs::rename(path, path.with_extension("json.corrupt"));
                    ProfileStore::default()
                }
            },
            Err(_) => ProfileStore::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomic(path, &serde_json::to_vec_pretty(self)?)
    }
}

// ---------------------------------------------------------------- operations

impl ProfileStore {
    pub fn is_set_up(&self) -> bool {
        self.admin.is_some()
    }

    pub fn student(&self, id: &str) -> Option<&Student> {
        self.students.iter().find(|s| s.id == id)
    }

    fn student_mut(&mut self, id: &str) -> Result<&mut Student> {
        self.students.iter_mut().find(|s| s.id == id).ok_or_else(|| Error::msg("That student profile no longer exists."))
    }

    /// First-run onboarding: set the admin password and create the initial
    /// students. Fails if onboarding has already happened.
    pub fn onboard(&mut self, password_hash: String, students: Vec<NewStudent>) -> Result<()> {
        if self.is_set_up() {
            return Err(Error::msg("Brainbox is already set up."));
        }
        let mut staged = self.clone();
        staged.students.clear();
        for s in students {
            staged.add_student(s)?;
        }
        staged.admin = Some(Admin { password_hash, created_at: now() });
        *self = staged;
        Ok(())
    }

    pub fn add_student(&mut self, s: NewStudent) -> Result<StudentView> {
        let alias = clean_alias(&s.alias)?;
        self.ensure_unique_alias(&alias, None)?;
        let student = Student {
            id: uuid::Uuid::new_v4().to_string(),
            alias,
            first_name: clean_first_name(s.first_name.as_deref())?,
            pin_hash: None,
            created_at: now(),
        };
        self.students.push(student);
        Ok(self.view().students.pop().unwrap())
    }

    pub fn update_student(&mut self, id: &str, s: NewStudent) -> Result<()> {
        let alias = clean_alias(&s.alias)?;
        self.ensure_unique_alias(&alias, Some(id))?;
        let first_name = clean_first_name(s.first_name.as_deref())?;
        let st = self.student_mut(id)?;
        st.alias = alias;
        st.first_name = first_name;
        Ok(())
    }

    pub fn set_student_pin(&mut self, id: &str, pin_hash: Option<String>) -> Result<()> {
        self.student_mut(id)?.pin_hash = pin_hash;
        Ok(())
    }

    pub fn remove_student(&mut self, id: &str) -> Result<()> {
        let before = self.students.len();
        self.students.retain(|s| s.id != id);
        if self.students.len() == before {
            return Err(Error::msg("That student profile no longer exists."));
        }
        Ok(())
    }

    pub fn set_admin_password(&mut self, password_hash: String) -> Result<()> {
        let admin = self.admin.as_mut().ok_or_else(|| Error::msg("Brainbox isn't set up yet."))?;
        admin.password_hash = password_hash;
        Ok(())
    }

    pub fn set_lock_minutes(&mut self, minutes: u32) -> Result<()> {
        if !LOCK_MINUTES.contains(&minutes) {
            return Err(Error::msg(format!(
                "Auto-lock must be between {} and {} minutes.",
                LOCK_MINUTES.start(),
                LOCK_MINUTES.end()
            )));
        }
        self.settings.admin_lock_minutes = minutes;
        Ok(())
    }

    fn ensure_unique_alias(&self, alias: &str, except: Option<&str>) -> Result<()> {
        let taken = self
            .students
            .iter()
            .any(|s| Some(s.id.as_str()) != except && s.alias.to_lowercase() == alias.to_lowercase());
        if taken {
            return Err(Error::msg(format!("There's already a student called \"{alias}\".")));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- validation

fn clean_alias(alias: &str) -> Result<String> {
    let alias = alias.trim();
    if alias.is_empty() {
        return Err(Error::msg("Give the student a display name."));
    }
    if alias.chars().count() > MAX_ALIAS_LEN {
        return Err(Error::msg(format!("Display names can be at most {MAX_ALIAS_LEN} characters.")));
    }
    Ok(alias.to_string())
}

fn clean_first_name(name: Option<&str>) -> Result<Option<String>> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    if name.is_some_and(|n| n.chars().count() > MAX_FIRST_NAME_LEN) {
        return Err(Error::msg(format!("First names can be at most {MAX_FIRST_NAME_LEN} characters.")));
    }
    Ok(name.map(str::to_string))
}

pub fn validate_password(password: &str) -> Result<()> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(Error::msg(format!("The admin password needs at least {MIN_PASSWORD_LEN} characters.")));
    }
    Ok(())
}

pub fn validate_pin(pin: &str) -> Result<()> {
    if !PIN_LEN.contains(&pin.len()) || !pin.chars().all(|c| c.is_ascii_digit()) {
        return Err(Error::msg(format!("A PIN is {} to {} digits.", PIN_LEN.start(), PIN_LEN.end())));
    }
    Ok(())
}

// ---------------------------------------------------------------- hashing

/// Argon2id hash of a password or PIN, as a PHC string.
pub fn hash_secret(secret: &str) -> Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(secret.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| Error::msg(format!("Couldn't secure the password: {e}")))
}

pub fn verify_secret(secret: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| Argon2::default().verify_password(secret.as_bytes(), &h).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ns(alias: &str) -> NewStudent {
        NewStudent { alias: alias.into(), first_name: None }
    }

    #[test]
    fn hashes_verify() {
        let h = hash_secret("hunter22").unwrap();
        assert!(verify_secret("hunter22", &h));
        assert!(!verify_secret("hunter23", &h));
        assert!(!verify_secret("hunter22", "not a phc string"));
    }

    #[test]
    fn onboarding_runs_once() {
        let mut s = ProfileStore::default();
        assert!(!s.is_set_up());
        s.onboard("h".into(), vec![ns("Ada"), ns("Linus")]).unwrap();
        assert!(s.is_set_up());
        assert_eq!(s.students.len(), 2);
        assert!(s.onboard("h".into(), vec![]).is_err());
    }

    #[test]
    fn failed_onboarding_changes_nothing() {
        let mut s = ProfileStore::default();
        assert!(s.onboard("h".into(), vec![ns("Ada"), ns("ada")]).is_err());
        assert!(!s.is_set_up());
        assert!(s.students.is_empty());
    }

    #[test]
    fn aliases_are_unique_and_trimmed() {
        let mut s = ProfileStore::default();
        let a = s.add_student(ns("  Ada ")).unwrap();
        assert_eq!(a.alias, "Ada");
        assert!(s.add_student(ns("ADA")).is_err());
        assert!(s.add_student(ns("   ")).is_err());
        // Renaming to your own name (different case) is fine.
        s.update_student(&a.id, ns("ada")).unwrap();
    }

    #[test]
    fn pins_are_digits() {
        assert!(validate_pin("1234").is_ok());
        assert!(validate_pin("12345678").is_ok());
        assert!(validate_pin("123").is_err());
        assert!(validate_pin("12a4").is_err());
        assert!(validate_pin("123456789").is_err());
    }

    #[test]
    fn view_hides_hashes() {
        let mut s = ProfileStore::default();
        let a = s.add_student(ns("Ada")).unwrap();
        s.set_student_pin(&a.id, Some("secret-hash".into())).unwrap();
        let json = serde_json::to_string(&s.view()).unwrap();
        assert!(!json.contains("secret-hash"));
        assert!(json.contains("\"hasPin\":true"));
    }
}
