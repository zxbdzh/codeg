//! 跟踪 HTML 客体的创建、状态和可见性。

use super::surface::BrowserSurface;
use super::types::{Bounds, BrowserTabState};
use crate::app_error::AppCommandError;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub struct BrowserTab {
    pub state: BrowserTabState,
    pub surface: BrowserSurface,
    pub last_bounds: Bounds,
    pub visible: bool,
    pub load_seq: u64,
    pub visible_seq: u64,
    pub generation: u64,
    pub provisional_url: Option<String>,
}

impl BrowserTab {
    pub fn new(
        state: BrowserTabState,
        surface: BrowserSurface,
        last_bounds: Bounds,
        visible: bool,
    ) -> Self {
        Self {
            state,
            surface,
            last_bounds,
            visible,
            load_seq: 0,
            visible_seq: 0,
            generation: 0,
            provisional_url: None,
        }
    }
}

pub struct OpenReservation<'a> {
    registry: &'a BrowserRegistry,
    tab_id: String,
    consumed: bool,
}

impl Drop for OpenReservation<'_> {
    fn drop(&mut self) {
        if !self.consumed {
            self.registry.release_opening(&self.tab_id);
        }
    }
}

#[derive(Default)]
pub struct BrowserRegistry {
    tabs: Mutex<HashMap<String, BrowserTab>>,
    /// Ids whose open is under way (reserved, not yet inserted).
    opening: Mutex<HashSet<String>>,
    /// One async lock per tab for `set_visible`: a hide that first captures
    /// a freeze frame spans an await, and the request behind it must not
    /// apply in between (tokio's mutex hands the lock out in arrival order).
    visibility: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Source of `BrowserTab::generation`, never reused within a process.
    generations: AtomicU64,
}

impl BrowserRegistry {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, BrowserTab>> {
        self.tabs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The visibility lock of a tab (created on first use, dropped with the
    /// tab). The std mutex guarding the map is released before the caller
    /// awaits on the returned lock.
    pub fn visibility_lock(&self, tab_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .visibility
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        locks
            .entry(tab_id.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    fn release_opening(&self, tab_id: &str) {
        self.opening
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(tab_id);
    }

    /// Claim `tab_id` for an open that is about to build a surface. Fails
    /// when a tab with that id exists or another open of it is under way.
    /// Lock order: tabs, then opening.
    pub fn reserve(&self, tab_id: &str) -> Result<OpenReservation<'_>, AppCommandError> {
        let tabs = self.lock();
        let mut opening = self
            .opening
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if tabs.contains_key(tab_id) || !opening.insert(tab_id.to_string()) {
            return Err(AppCommandError::already_exists(format!(
                "browser tab {tab_id} is already open"
            )));
        }
        Ok(OpenReservation {
            registry: self,
            tab_id: tab_id.to_string(),
            consumed: false,
        })
    }

    /// Register a tab under the id its reservation holds.
    pub fn insert_reserved(
        &self,
        tab: BrowserTab,
        mut reservation: OpenReservation<'_>,
    ) -> Result<(), AppCommandError> {
        debug_assert_eq!(reservation.tab_id, tab.state.tab_id);
        reservation.consumed = true;
        let id = reservation.tab_id.clone();
        let result = self.insert(tab);
        self.release_opening(&id);
        result
    }

    fn insert(&self, mut tab: BrowserTab) -> Result<(), AppCommandError> {
        tab.generation = self.generations.fetch_add(1, Ordering::Relaxed) + 1;
        let mut tabs = self.lock();
        let id = tab.state.tab_id.clone();
        if tabs.contains_key(&id) {
            return Err(AppCommandError::already_exists(format!(
                "browser tab {id} is already open"
            )));
        }
        tabs.insert(id, tab);
        Ok(())
    }

    /// A clone of the surface handle, to be used with the lock released.
    pub fn surface(&self, tab_id: &str) -> Option<BrowserSurface> {
        self.lock().get(tab_id).map(|t| t.surface.clone())
    }

    /// Mutate a tab under the lock and return whatever the closure produced,
    /// or `None` when the tab is gone. Keep the closure free of surface calls.
    pub fn update<R>(&self, tab_id: &str, f: impl FnOnce(&mut BrowserTab) -> R) -> Option<R> {
        self.lock().get_mut(tab_id).map(f)
    }

    /// Update and hand back the resulting state (the usual "mutate then emit"
    /// shape).
    pub fn update_state(
        &self,
        tab_id: &str,
        f: impl FnOnce(&mut BrowserTabState),
    ) -> Option<BrowserTabState> {
        self.update(tab_id, |tab| {
            f(&mut tab.state);
            tab.state.clone()
        })
    }

    pub fn remove(&self, tab_id: &str) -> Option<BrowserTab> {
        self.remove_if(tab_id, |_| true)
    }

    /// Detach the tab under `tab_id` only if `matches` says so about the tab
    /// that is there NOW — a tab id is reused across incarnations, and a
    /// caller that decided on an earlier snapshot must not remove a tab it
    /// never looked at.
    pub fn remove_if(
        &self,
        tab_id: &str,
        matches: impl FnOnce(&BrowserTab) -> bool,
    ) -> Option<BrowserTab> {
        // Lock order everywhere: tabs, then visibility (never the reverse),
        // and the lock entry goes while the tabs lock is still held — a tab
        // inserted under the same id in between would otherwise lose its
        // own, freshly created lock.
        let mut tabs = self.lock();
        if !tabs.get(tab_id).is_some_and(matches) {
            return None;
        }
        let removed = tabs.remove(tab_id);
        if removed.is_some() {
            self.visibility
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(tab_id);
        }
        removed
    }

    /// Detach every tab owned by a window (called when that window is
    /// destroyed); the caller closes the returned surfaces.
    pub fn remove_by_owner(&self, owner_window: &str) -> Vec<BrowserTab> {
        let mut tabs = self.lock();
        let ids: Vec<String> = tabs
            .values()
            .filter(|t| t.state.owner_window == owner_window)
            .map(|t| t.state.tab_id.clone())
            .collect();
        let removed: Vec<BrowserTab> = ids.into_iter().filter_map(|id| tabs.remove(&id)).collect();
        // Same order and same reason as `remove`: still under the tabs lock.
        let mut locks = self
            .visibility
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for tab in &removed {
            locks.remove(&tab.state.tab_id);
        }
        removed
    }
}
