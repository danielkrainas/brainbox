//! Who is using the shell right now. Kept in memory only: every launch starts
//! at the chooser.
//!
//! The backend is the authority on admin mode. Admin commands call
//! [`AppState::require_admin`](crate::state::AppState::require_admin), which
//! also enforces the inactivity lock; the UI runs its own idle timer so the
//! screen locks on time even when nothing calls the backend.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::error::{Error, Result};

/// Message for commands refused because admin mode is (or just became)
/// locked. The UI matches on this prefix to return to the chooser.
pub const ADMIN_LOCKED: &str = "Admin mode is locked.";

/// Wrong guesses allowed before a profile is briefly locked.
const MAX_ATTEMPTS: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default)]
pub enum Session {
    #[default]
    None,
    Student { id: String },
    Admin { last_active: Instant },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SessionView {
    None,
    Student { id: String },
    Admin,
}

impl Session {
    pub fn view(&self) -> SessionView {
        match self {
            Session::None => SessionView::None,
            Session::Student { id } => SessionView::Student { id: id.clone() },
            Session::Admin { .. } => SessionView::Admin,
        }
    }

    /// Check admin mode is active and hasn't idled out, and count this as
    /// activity. An idled-out admin session is ended.
    pub fn check_admin(&mut self, timeout: Duration) -> Result<()> {
        match self {
            Session::Admin { last_active } if last_active.elapsed() <= timeout => {
                *last_active = Instant::now();
                Ok(())
            }
            Session::Admin { .. } => {
                *self = Session::None;
                Err(Error::msg(format!("{ADMIN_LOCKED} It locked after a period of inactivity.")))
            }
            _ => Err(Error::msg(format!("{ADMIN_LOCKED} Enter the admin password to continue."))),
        }
    }

    /// End an admin session that has idled out, without counting as activity.
    /// Returns whether it ended.
    pub fn expire_if_idle(&mut self, timeout: Duration) -> bool {
        if matches!(self, Session::Admin { last_active } if last_active.elapsed() > timeout) {
            *self = Session::None;
            return true;
        }
        false
    }
}

/// Failed password/PIN attempts, keyed by "admin" or a student id.
#[derive(Debug, Default)]
pub struct Attempts {
    failures: HashMap<String, (u32, Instant)>,
}

impl Attempts {
    /// Refuse while `key` is locked out from too many wrong guesses.
    pub fn check(&mut self, key: &str) -> Result<()> {
        if let Some((n, last)) = self.failures.get(key) {
            if *n >= MAX_ATTEMPTS {
                let left = LOCKOUT.saturating_sub(last.elapsed());
                if !left.is_zero() {
                    return Err(Error::msg(format!("Too many tries. Wait {} seconds and try again.", left.as_secs().max(1))));
                }
                self.failures.remove(key);
            }
        }
        Ok(())
    }

    pub fn fail(&mut self, key: &str) {
        let e = self.failures.entry(key.to_string()).or_insert((0, Instant::now()));
        e.0 += 1;
        e.1 = Instant::now();
    }

    pub fn clear(&mut self, key: &str) {
        self.failures.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admin_idles_out() {
        let mut s = Session::Admin { last_active: Instant::now() };
        assert!(s.check_admin(Duration::from_secs(60)).is_ok());
        s = Session::Admin { last_active: Instant::now() - Duration::from_secs(120) };
        let err = s.check_admin(Duration::from_secs(60)).unwrap_err().to_string();
        assert!(err.starts_with(ADMIN_LOCKED));
        assert!(matches!(s, Session::None));
    }

    #[test]
    fn students_are_not_admins() {
        let mut s = Session::Student { id: "x".into() };
        assert!(s.check_admin(Duration::from_secs(60)).is_err());
        assert!(matches!(s, Session::Student { .. }), "a student session isn't ended by an admin check");
    }

    #[test]
    fn locks_out_after_repeated_failures() {
        let mut a = Attempts::default();
        for _ in 0..MAX_ATTEMPTS {
            assert!(a.check("admin").is_ok());
            a.fail("admin");
        }
        assert!(a.check("admin").is_err());
        assert!(a.check("someone-else").is_ok());
        a.clear("admin");
        assert!(a.check("admin").is_ok());
    }
}
