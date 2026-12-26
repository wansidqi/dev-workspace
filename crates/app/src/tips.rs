//! Tooltip texts, keyed by the name of a control's element id.
//!
//! The shared buttons, icon buttons, checkboxes, segments and chips in
//! `ui.rs` look their id up here and show the tip on hover, so the wording for
//! a whole screen lives in one place and a newcomer can learn the screen by
//! pointing at things. Ids with a number suffix (`("file-check", 7)`) match by
//! their name. Add a line here to give a control a tooltip.
//!
//! Keep them short: a title of a few words and at most one plain sentence.

/// `(title, what-it-does)` for the control with this id name.
pub fn lookup(name: &str) -> Option<(&'static str, Option<&'static str>)> {
    let tip = |title, hint| Some((title, Some(hint)));
    match name {
        // ---- Changes: header ---------------------------------------------
        "changes-back" => Some(("Back to the project", None)),
        "changes-all-branches" => tip(
            "Branches for all repos",
            "Switch or create a branch in every repo at once.",
        ),
        "changes-refresh" => tip(
            "Refresh",
            "Re-reads every repo; this also happens when you return here.",
        ),
        "changes-notice-dismiss" => Some(("Dismiss", None)),
        "changes-repo-all" => Some(("Show every repo", None)),
        "changes-scope-all" => tip(
            "Repos from every project",
            "Shows each linked repo once, across all projects.",
        ),
        "changes-scope-project" => Some(("Only this project's repos", None)),
        "changes-repo-filter" => tip(
            "Show this repo",
            "Click several to combine them; a commit goes to the repos shown.",
        ),

        // ---- Changes: a repo's row and its files -----------------------------
        "repo-collapse" => Some(("Collapse or expand", None)),
        "repo-check" => tip(
            "Stage or unstage all",
            "Staged files go into the next commit.",
        ),
        "repo-branch" => tip(
            "Change branch",
            "Switch, create, rename or delete branches in this repo.",
        ),
        "changes-fetch" => tip(
            "Fetch",
            "Checks every shown repo's remote for new commits without changing your files.",
        ),
        "changes-pull" => tip(
            "Pull",
            "Brings new remote commits into the current branch of every shown repo.",
        ),
        "changes-push" => tip(
            "Push",
            "Sends your commits to the remote; publishes a branch the first time.",
        ),
        "changes-clone" => tip(
            "Clone a repository",
            "Downloads a repo and links it to this project.",
        ),
        "repo-sync" => tip(
            "Sync",
            "Fetch, pull what is new and push what is yours, for this repo.",
        ),
        "repo-history" => tip(
            "History, merge and rewrite",
            "Squash, reorder, reword, revert, cherry-pick, undo or merge a branch.",
        ),
        "op-continue" => tip(
            "Continue",
            "Finishes the operation once every conflict is resolved.",
        ),
        "op-skip" => tip(
            "Skip this commit",
            "Leaves out the commit it stopped on and goes on.",
        ),
        "op-abort" => tip(
            "Abort",
            "Stops and puts the repo back as it was before it started.",
        ),
        "conflict-mine" => tip(
            "Keep my version",
            "Uses the file as it is on the branch you are on.",
        ),
        "conflict-theirs" => tip(
            "Take their version",
            "Uses the incoming branch's file.",
        ),
        "conflict-resolved" => tip(
            "Mark resolved",
            "Use after editing the file by hand; refused while conflict markers remain.",
        ),
        "history-action" => tip(
            "Change what happens",
            "Cycles Pick, Squash, Fixup, Drop. Squash and Fixup join the commit below.",
        ),
        "repo-ci" => tip(
            "CI checks",
            "Status of this branch's checks on GitHub. Click for pull requests.",
        ),
        "history-prs" => tip(
            "Pull requests",
            "See open pull requests or open one from this branch (GitHub, if enabled in Settings).",
        ),
        "history-up" => Some(("Move newer", None)),
        "history-down" => Some(("Move older", None)),
        "history-reword" => Some(("Change the message", None)),
        "history-revert" => tip(
            "Revert this commit",
            "Adds a new commit that undoes it; history is not rewritten.",
        ),
        "history-pick" => Some(("Select for cherry-pick", None)),
        "history-undo" => tip(
            "Undo last commit",
            "Moves the branch back one commit and keeps its changes staged.",
        ),
        "history-merge" => Some(("Merge a branch into this one", None)),
        "history-force-push" => tip(
            "Force push",
            "Replaces the remote branch with yours, but only if nobody pushed since your last fetch.",
        ),
        "repo-stash-now" => tip(
            "Stash all changes",
            "Sets every change aside for this branch; restore from Stashed.",
        ),
        "repo-discard" => tip(
            "Discard all changes",
            "Throws away every change in this repo; you are asked first.",
        ),
        "file-check" => tip(
            "Include in the commit",
            "A dash means only part of the file is staged.",
        ),
        "file-stash" => tip(
            "Stash this file",
            "Set just this file aside; the rest stays.",
        ),
        "file-open" => tip("Open in IDE", "Double-clicking the file does the same."),
        "file-discard" => tip("Discard this file's changes", "You are asked first."),

        // ---- Changes: the stash ------------------------------------------------
        "stash-collapse" => Some(("Collapse or expand", None)),
        "stash-restore" => tip(
            "Restore stashed files",
            "Puts back the ticked files (all if none), keeping newer edits.",
        ),
        "stash-discard" => tip(
            "Delete from the stash",
            "Removes the ticked files (all if none); you are asked first.",
        ),
        "stash-check" => tip("Select", "Pick the files to restore or delete."),
        "stash-restore-one" => tip(
            "Restore this file",
            "Puts it back and removes it from the stash.",
        ),
        "stash-diff-restore" => tip(
            "Restore this file",
            "Puts it back and removes it from the stash.",
        ),
        "stash-diff-discard" => tip("Delete from the stash", "You are asked first."),

        // ---- Changes: reading and staging a diff -------------------------------
        "side-unstaged" => tip(
            "Not staged yet",
            "Edits that won't be committed until you stage them.",
        ),
        "side-staged" => tip("Staged", "These go into the next commit."),
        "hunk-stage" => tip(
            "Stage or unstage this block",
            "Moves only this group of changes.",
        ),
        "hunk-discard" => tip("Discard this block", "You are asked first."),
        "line-check" => tip("Select line", "Shift-click to select a range."),
        "lines-stage" => tip(
            "Stage or unstage the lines",
            "Only the selected lines move.",
        ),
        "lines-discard" => tip("Discard the selected lines", "You are asked first."),
        "lines-clear" => Some(("Clear selection", None)),

        // ---- Changes: commit box ------------------------------------------------
        "changes-task-link" => tip(
            "Link to a task",
            "New commits show on the task's Commits tab.",
        ),
        "changes-amend" => tip(
            "Amend last commit",
            "Replaces the previous commit; not for ones already pushed.",
        ),
        "changes-commit" => tip(
            "Commit staged files",
            "One commit in each repo that has staged files.",
        ),

        // ---- Changes: popovers ---------------------------------------------------
        "popover-close" => Some(("Close", None)),
        "mode-bring" => tip(
            "Bring your changes",
            "They move to the new branch, unless one would be overwritten.",
        ),
        "mode-stash" => tip(
            "Stash them first",
            "They wait in this branch's stash until you come back.",
        ),
        "branch-rename" => Some(("Rename", None)),
        "branch-delete" => tip(
            "Delete branch",
            "Asks first if it has commits that aren't merged.",
        ),
        "use-task-branch" => tip(
            "Use the task's branch",
            "Switches every repo, creating it where missing.",
        ),
        "confirm-yes" => Some(("Do it", None)),
        "confirm-no" => Some(("Cancel", None)),

        // ---- Notes and checklists ------------------------------------------
        "note-new-todo" => tip(
            "New checklist",
            "A markdown note with a checklist icon.",
        ),
        "task-note-rename" => Some(("Rename note", None)),
        "note-split-swap" => tip(
            "Swap sides",
            "Put the editor on the other side of the preview. Both scroll together.",
        ),
        "task-collapse" => Some(("Fold or unfold subtasks", None)),
        "tasks-fold-all" => Some(("Fold or unfold every task with subtasks", None)),

        // ---- Credentials vault ---------------------------------------------
        "cred-new" => tip(
            "New credential",
            "Opens the form to save a password, token or key.",
        ),
        "cred-edit" => tip(
            "Edit credential",
            "Change its name, username, host or password.",
        ),
        "cred-delete" => Some(("Delete credential", None)),
        "cred-env-add" => tip(
            "Add .env block",
            "A named group of KEY=value lines, stored encrypted.",
        ),
        "cred-env-edit" => Some(("Edit .env block", None)),
        "cred-env-copy" => tip(
            "Copy .env block",
            "Copies its KEY=value lines; the clipboard clears after 30 seconds.",
        ),
        "cred-env-delete" => Some(("Delete .env block", None)),

        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_ids_have_tips_and_unknown_ones_do_not() {
        assert!(lookup("repo-stash-now").is_some());
        assert!(lookup("some-other-screen-button").is_none());
    }

    #[test]
    fn tips_stay_short() {
        // A tooltip is a glance: a few words, and at most one short sentence.
        for name in [
            "changes-all-branches",
            "changes-refresh",
            "changes-repo-filter",
            "repo-check",
            "repo-branch",
            "repo-stash-now",
            "repo-discard",
            "file-check",
            "file-stash",
            "file-open",
            "file-discard",
            "stash-restore",
            "stash-discard",
            "stash-restore-one",
            "side-unstaged",
            "hunk-stage",
            "line-check",
            "lines-stage",
            "changes-task-link",
            "changes-amend",
            "changes-commit",
            "mode-bring",
            "mode-stash",
            "branch-delete",
            "use-task-branch",
        ] {
            let (title, hint) = lookup(name).unwrap();
            assert!(title.len() <= 32, "{name}: title `{title}`");
            let hint = hint.unwrap_or_else(|| panic!("{name} has no hint"));
            assert!(hint.len() <= 80, "{name}: hint is {} chars", hint.len());
            assert!(!hint.contains('/'), "{name}: no paths in tooltips");
            assert_eq!(hint.matches('.').count(), 1, "{name}: one sentence");
        }
    }
}
