//! Timesheet helpers of `AppState`, in their own file to keep `state.rs`
//! small. The panel loads and saves months through the API client directly on
//! a background task; settings are saved through [`AppState`].

use super::AppState;
use devspace_core::{ProjectId, Repo, TimesheetSettings};

/// An active project and the repos its timesheet reads commits from.
#[derive(Debug, Clone)]
pub struct TimesheetProject {
    pub id: ProjectId,
    pub name: String,
    pub repos: Vec<Repo>,
}

impl AppState {
    pub fn save_timesheet_settings(&self, settings: &TimesheetSettings) -> Result<(), String> {
        self.api
            .save_timesheet_settings(settings)
            .map_err(|e| e.message)
    }

    /// Active (unarchived) projects in sidebar order, each with its repos,
    /// served from the repos cache (missing projects are fetched and cached).
    #[cfg(test)]
    pub fn timesheet_projects(&self) -> Vec<TimesheetProject> {
        self.fill_repo_cache();
        let cache = self.repo_cache.borrow();
        self.projects
            .iter()
            .map(|p| TimesheetProject {
                id: p.id,
                name: p.name.clone(),
                repos: cache.get(&p.id).cloned().unwrap_or_default(),
            })
            .filter(|p| !p.repos.is_empty())
            .collect()
    }
}
