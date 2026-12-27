//! Timesheet helpers of `AppState`, in their own file to keep `state.rs`
//! small. Every call goes through the HTTP API.

use super::AppState;
use devspace_core::{ProjectId, Repo, TimesheetRow, TimesheetSettings};

/// An active project and the repos its timesheet reads commits from.
#[derive(Debug, Clone)]
pub struct TimesheetProject {
    pub id: ProjectId,
    pub name: String,
    pub repos: Vec<Repo>,
}

/// One saved month: remarks plus each active project's lines.
pub struct TimesheetMonth {
    /// False until the month has been saved once; the view syncs from git
    /// automatically the first time it opens an unsaved month.
    pub saved: bool,
    pub remarks: String,
    pub tables: Vec<(ProjectId, Vec<TimesheetRow>)>,
}

impl AppState {
    pub fn timesheet_settings(&self) -> TimesheetSettings {
        self.api.timesheet_settings().unwrap_or_default()
    }

    pub fn save_timesheet_settings(&self, settings: &TimesheetSettings) -> Result<(), String> {
        self.api
            .save_timesheet_settings(settings)
            .map_err(|e| e.message)
    }

    /// Active (unarchived) projects in sidebar order, each with its repos.
    /// Projects with no linked git repo have no commits to report, so they
    /// are left out of the timesheet.
    pub fn timesheet_projects(&self) -> Vec<TimesheetProject> {
        let api = self.api.clone();
        std::thread::scope(|scope| {
            let handles: Vec<_> = self
                .projects
                .iter()
                .map(|p| {
                    let api = api.clone();
                    (p, scope.spawn(move || api.list_repos(p.id)))
                })
                .collect();
            handles
                .into_iter()
                .map(|(p, handle)| TimesheetProject {
                    id: p.id,
                    name: p.name.clone(),
                    repos: handle.join().ok().and_then(|r| r.ok()).unwrap_or_default(),
                })
                .filter(|p| !p.repos.is_empty())
                .collect()
        })
    }

    /// The saved lines of every active project for `month`.
    pub fn load_timesheet_month(&self, month: &str) -> Result<TimesheetMonth, String> {
        let loaded = self
            .api
            .load_timesheet_month(month)
            .map_err(|e| e.message)?;
        let mut by_project: std::collections::HashMap<ProjectId, Vec<TimesheetRow>> =
            loaded.tables.into_iter().collect();
        // Sidebar order; a project the server did not return has no lines yet.
        let tables = self
            .projects
            .iter()
            .map(|project| {
                (
                    project.id,
                    by_project.remove(&project.id).unwrap_or_default(),
                )
            })
            .collect();
        Ok(TimesheetMonth {
            saved: loaded.saved,
            remarks: loaded.remarks,
            tables,
        })
    }

    pub fn save_timesheet_month(
        &self,
        month: &str,
        remarks: &str,
        tables: &[(ProjectId, Vec<TimesheetRow>)],
    ) -> Result<(), String> {
        self.api
            .save_timesheet_month(month, remarks, tables)
            .map_err(|e| e.message)
    }
}
