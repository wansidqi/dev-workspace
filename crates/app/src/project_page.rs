//! The project page: what you land on after picking a project.
//!
//! Composition: a header (name, meta, the two actions people reach for) over
//! a one-line status strip, then the work itself. Tasks take the wide column
//! as a flat, scannable list; notes, files and repositories sit in a narrower
//! rail beside it (stacked below on narrow windows). Settings and backup live
//! in their own view, not here.

use std::collections::HashMap;

use crate::motion;
use crate::theme::{GlassTheme, TypeScale};
use crate::ui::{
    button, chip, empty_state, filter_chip, icon, icon_button, section_label, status_style,
    ButtonKind, Icon,
};
use crate::{date, flatten_tasks, shell, status_label, Root};
use devspace_core::{Note, NoteKind, Project, Repo, RepoId, Task, TaskId, TaskStatus};
use gpui::{div, prelude::*, px, relative, AnyElement, Context, Div, Hsla, Window};

/// Hover keys for task and note rows start here so they never collide with
/// the sidebar's (see `PROJECT_HOVER_KEY_BASE`).
const TASK_HOVER_KEY_BASE: u64 = 2_000_000;
const NOTE_HOVER_KEY_BASE: u64 = 3_000_000;

/// The canvas must be at least this wide for the side rail to sit beside the
/// tasks; below it the rail stacks underneath.
const TWO_COLUMN_MIN_WIDTH: f32 = 960.0;
const RAIL_WIDTH: f32 = 340.0;

/// The two tabs of the project page's main column.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ProjectTab {
    Notes,
    Tasks,
}

/// Colour for each task status, shared by the strip, rows and chips.
fn status_color(theme: &GlassTheme, status: TaskStatus) -> Hsla {
    status_style(theme, status).1
}

/// Icon for a note kind.
fn note_icon(kind: NoteKind) -> Icon {
    match kind {
        NoteKind::Note => Icon::FileText,
        NoteKind::Todo => Icon::ListChecks,
        NoteKind::Script => Icon::Script,
        NoteKind::Sql => Icon::Database,
    }
}

/// Counts of tasks per status, in display order.
fn status_counts(tasks: &[Task]) -> [(TaskStatus, usize); 4] {
    let count = |status| tasks.iter().filter(|t| t.status == status).count();
    [
        (TaskStatus::Todo, count(TaskStatus::Todo)),
        (TaskStatus::InProgress, count(TaskStatus::InProgress)),
        (TaskStatus::Blocked, count(TaskStatus::Blocked)),
        (TaskStatus::Done, count(TaskStatus::Done)),
    ]
}

/// A segmented bar showing how the project's tasks divide across statuses,
/// with a legend of counts beneath it.
fn status_strip(theme: &GlassTheme, tasks: &[Task]) -> Div {
    let theme = *theme;
    let counts = status_counts(tasks);
    let total: usize = counts.iter().map(|(_, n)| n).sum();
    // Keyed by project so switching projects shows the new split at once; only
    // a change within the same project moves.
    let project = tasks.first().map_or(0, |t| t.project_id.0 as u64);
    let bar = div()
        .flex()
        .h(px(6.0))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(theme.surface_sunken)
        .children(counts.iter().enumerate().map(|(i, (status, n))| {
            // Every status keeps a segment (zero-width when empty) so a count
            // changing slides the boundaries instead of popping segments in.
            let share = if total == 0 {
                0.0
            } else {
                *n as f32 / total as f32
            };
            motion::follow(
                div().h_full().bg(status_color(&theme, *status)),
                ("status-segment", project * 8 + i as u64),
                share,
                |seg, w| seg.w(relative(w)),
            )
        }));
    let legend = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(theme.space_5)
        .gap_y(theme.space_1)
        .children(counts.iter().map(|(status, n)| {
            div()
                .flex()
                .items_center()
                .gap(theme.space_2)
                .child(
                    div()
                        .size(px(8.0))
                        .rounded_full()
                        .bg(status_color(&theme, *status)),
                )
                .child(
                    div()
                        .t_body()
                        .t_code()
                        .t_strong()
                        .text_color(theme.text_primary)
                        .child(n.to_string()),
                )
                .child(
                    div()
                        .t_small()
                        .text_color(theme.text_secondary)
                        .child(status_label(*status)),
                )
        }));
    div()
        .flex()
        .flex_col()
        .gap(theme.space_3)
        .child(bar)
        .child(legend)
}

/// A small count with an icon, for task-row metadata.
fn meta_count(theme: &GlassTheme, glyph: Icon, count: usize) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .t_small()
        .t_code()
        .text_color(theme.text_muted)
        .child(icon(glyph, 12.0, theme.text_muted))
        .child(count.to_string())
}

/// A rail section: label with a count and an optional action, then content.
fn rail_section(
    theme: &GlassTheme,
    title: &str,
    count: Option<usize>,
    content: impl IntoElement,
) -> Div {
    let theme = *theme;
    div()
        .flex()
        .flex_col()
        .gap(theme.space_2)
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.space_2)
                .h(px(24.0))
                .child(section_label(&theme, title))
                .children(count.map(|n| {
                    div()
                        .t_micro()
                        .t_code()
                        .text_color(theme.text_muted)
                        .child(n.to_string())
                })),
        )
        .child(content)
}

impl Root {
    /// The project page, or the "pick a project" state when none is selected.
    pub(crate) fn project_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let state = self.state.read(cx);
        let Some(project) = state
            .selected_project
            .and_then(|id| state.projects.iter().find(|p| p.id == id))
            .cloned()
        else {
            return self.no_project_state(cx);
        };

        let raw_tasks = state.tasks.clone();
        let tasks_flat = flatten_tasks(&state.tasks);
        // Tag filter: keep only tasks with the tag (any depth), flattened to
        // one level since their parents may be filtered out. A filter whose
        // tag no longer exists anywhere is ignored rather than showing nothing.
        let project_tags = state.project_tags();
        let active_tag: Option<String> = self.tag_filter.clone().filter(|wanted| {
            project_tags
                .iter()
                .any(|(name, _)| name.to_lowercase() == wanted.to_lowercase())
        });
        let mut tasks: Vec<(Task, usize)> = match &active_tag {
            Some(tag) => tasks_flat
                .into_iter()
                .filter(|(t, _)| t.has_tag(tag))
                .map(|(t, _)| (t, 0))
                .collect(),
            None => tasks_flat
                .into_iter()
                .filter(|(_, depth)| *depth == 0)
                .collect(),
        };
        // Most recently updated first.
        tasks.sort_by_key(|(t, _)| std::cmp::Reverse(t.updated_at));
        // Per task: (direct subtasks, attachments, mapped commits), for row badges.
        let mut task_counts: HashMap<TaskId, (usize, usize, usize)> = HashMap::new();
        for task in state.tasks.iter() {
            if let Some(parent) = task.parent_id {
                task_counts.entry(parent).or_default().0 += 1;
            }
        }
        for attachment in &state.attachments {
            if let Some(t) = attachment.task_id {
                task_counts.entry(t).or_default().1 += 1;
            }
        }
        for link in &state.commit_links {
            task_counts.entry(link.task_id).or_default().2 += 1;
        }
        // Mapped commits per repo, so unlinking a repo can warn first.
        let mut repo_link_counts: HashMap<RepoId, usize> = HashMap::new();
        for link in &state.commit_links {
            *repo_link_counts.entry(link.repo_id).or_default() += 1;
        }
        let mut notes = state.project_notes();
        notes.sort_by_key(|n| std::cmp::Reverse(n.updated_at));
        let repos = state.repos.clone();
        let unreadable_repos = state.unreadable_repos.clone();

        let window_width = f32::from(window.viewport_size().width);
        let terminal_width = if self.terminal_open {
            self.terminal_panel
                .read(cx)
                .effective_width(window_width, cx)
                + 8.0
        } else {
            0.0
        };
        let canvas_width = window_width - shell::SIDEBAR_WIDTH - terminal_width - 8.0;
        let two_columns = canvas_width >= TWO_COLUMN_MIN_WIDTH;

        let header = self.project_header(&project, &raw_tasks, repos.len(), cx);
        // Notes open first; a project without notes opens on Tasks. A tab the
        // person picked sticks, but only within the project they picked it in.
        let note_count = notes.len();
        let task_count = tasks.len();
        let tab = match self.project_tab {
            Some((id, tab)) if id == project.id.0 as i64 => tab,
            _ if note_count > 0 => ProjectTab::Notes,
            _ => ProjectTab::Tasks,
        };
        let pid = project.id.0 as i64;
        let tab_bar = crate::ui::tab_bar(&theme)
            .child(
                crate::ui::tab(
                    &theme,
                    "project-tab-notes",
                    "Notes",
                    Some(note_count),
                    tab == ProjectTab::Notes,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.project_tab = Some((pid, ProjectTab::Notes));
                    cx.notify();
                })),
            )
            .child(
                crate::ui::tab(
                    &theme,
                    "project-tab-tasks",
                    "Tasks",
                    Some(task_count),
                    tab == ProjectTab::Tasks,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.project_tab = Some((pid, ProjectTab::Tasks));
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .when(tab == ProjectTab::Tasks, |d| d.child(self.sync_status(cx)));
        let tab_body: AnyElement = match tab {
            ProjectTab::Notes => self.notes_panel(notes, cx).into_any_element(),
            ProjectTab::Tasks => self
                .tasks_section(
                    &tasks,
                    raw_tasks.is_empty(),
                    &task_counts,
                    &project_tags,
                    active_tag.as_deref(),
                    cx,
                )
                .into_any_element(),
        };
        let main_section: AnyElement = div()
            .flex()
            .flex_col()
            .gap(theme.space_4)
            .child(tab_bar)
            .child(tab_body)
            .into_any_element();
        let rail = self.project_rail(repos, &repo_link_counts, &unreadable_repos, cx);

        let body = if two_columns {
            div()
                .flex()
                .items_start()
                .gap(theme.space_8)
                .child(div().flex_1().min_w(px(0.0)).child(main_section))
                .child(
                    div()
                        .flex_none()
                        .w(px(RAIL_WIDTH))
                        .pl(theme.space_6)
                        .border_l_1()
                        .border_color(theme.border_subtle)
                        .child(rail),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap(theme.space_8)
                .child(main_section)
                .child(rail)
        };

        div()
            .id("project-page")
            .flex()
            .flex_col()
            .items_center()
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .px(theme.space_8)
                    .pt(theme.space_6)
                    .pb(px(48.0))
                    .gap(theme.space_6)
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }

    /// Shown when no project is selected (first launch, or after archiving).
    fn no_project_state(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .child(empty_state(
                &theme,
                Icon::Folder,
                "Select or create a project",
                "A project keeps its tasks, notes, files, repositories and credentials together.",
                Some(
                    button(
                        &theme,
                        "empty-new-project",
                        ButtonKind::Primary,
                        Some(Icon::Plus),
                        "New project",
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.run_command(crate::palette_rank::Command::NewProject, window, cx);
                    }))
                    .into_any_element(),
                ),
            ))
            .into_any_element()
    }

    /// Name, one line of context, the status strip, and the primary actions.
    fn project_header(
        &mut self,
        project: &Project,
        tasks: &[Task],
        repo_count: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let meta = format!(
            "Created {} · {} repo{}",
            date::format_date(project.created_at),
            repo_count,
            if repo_count == 1 { "" } else { "s" }
        );
        let folder_path = self.state.read(cx).project_folder_path.clone();
        let has_folder = folder_path.is_some();
        let folder_label = folder_path
            .unwrap_or_else(|| "No project folder: Open in IDE uses the first repo".to_string());
        div()
            .flex()
            .flex_col()
            .gap(theme.space_5)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .justify_between()
                    .gap_x(theme.space_4)
                    .gap_y(theme.space_3)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(220.0))
                            .gap(theme.space_1)
                            .child(
                                div()
                                    .t_display()
                                    .text_color(theme.text_primary)
                                    .truncate()
                                    .child(project.name.clone()),
                            )
                            .child(div().t_small().text_color(theme.text_secondary).child(meta))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.space_1)
                                    .min_w(px(0.0))
                                    .child(icon(Icon::FolderOpen, 13.0, theme.text_muted))
                                    .child(
                                        div()
                                            .t_small()
                                            .t_code()
                                            .truncate()
                                            .text_color(if has_folder {
                                                theme.text_secondary
                                            } else {
                                                theme.text_muted
                                            })
                                            .child(folder_label),
                                    )
                                    .when(has_folder, |d| {
                                        d.child(
                                            icon_button(
                                                &theme,
                                                Icon::X,
                                                "project-folder-clear",
                                                theme.text_muted,
                                            )
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.state.update(cx, |state, cx| {
                                                        state.set_project_folder(None);
                                                        cx.notify();
                                                    });
                                                }),
                                            ),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(theme.space_2)
                            .child(
                                button(
                                    &theme,
                                    "browse-project-folder",
                                    ButtonKind::Secondary,
                                    Some(Icon::FolderOpen),
                                    "Set folder",
                                )
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.browse_project_folder(cx)),
                                ),
                            )
                            .child(
                                button(
                                    &theme,
                                    "open-terminal",
                                    ButtonKind::Secondary,
                                    Some(Icon::Terminal),
                                    "Terminal",
                                )
                                .on_click({
                                    let name = project.name.clone();
                                    cx.listener(move |this, _, window, cx| {
                                        let dir = this.state.read(cx).terminal_cwd();
                                        this.open_terminal_in(dir, name.clone(), window, cx);
                                    })
                                }),
                            )
                            .child(
                                button(
                                    &theme,
                                    "open-in-ide",
                                    ButtonKind::Secondary,
                                    Some(Icon::Code),
                                    "Open in IDE",
                                )
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.workspace_tools
                                            .update(cx, |tools, cx| tools.open_in_ide(cx));
                                    },
                                )),
                            )
                            .child(
                                button(
                                    &theme,
                                    "header-new-task",
                                    ButtonKind::Primary,
                                    Some(Icon::Plus),
                                    "New task",
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let focus =
                                            this.new_task_input.read(cx).focus_handle.clone();
                                        window.focus(&focus, cx);
                                    },
                                )),
                            ),
                    ),
            )
            .child(status_strip(&theme, tasks))
    }

    /// The task list: heading, tag filters, the add field, then rows.
    fn tasks_section(
        &mut self,
        tasks: &[(Task, usize)],
        no_tasks_at_all: bool,
        task_counts: &HashMap<TaskId, (usize, usize, usize)>,
        project_tags: &[(String, usize)],
        active_tag: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let editing_task_id = self.editing_task.as_ref().map(|(id, _)| *id);

        let filters = (!project_tags.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme.space_1)
                .child(
                    filter_chip(&theme, "tag-filter-all", "All", active_tag.is_none()).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.tag_filter = None;
                            cx.notify();
                        }),
                    ),
                )
                .children(project_tags.iter().enumerate().map(|(ix, (name, count))| {
                    let active =
                        active_tag.is_some_and(|t| t.to_lowercase() == name.to_lowercase());
                    let wanted = name.clone();
                    filter_chip(
                        &theme,
                        ("tag-filter", ix as u64),
                        format!("{name} · {count}"),
                        active,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tag_filter = Some(wanted.clone());
                        cx.notify();
                    }))
                }))
        });

        let rows: Vec<AnyElement> = tasks
            .iter()
            .map(|(task, _)| self.task_row(task, task_counts, editing_task_id, cx))
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(theme.space_3)
            .children(filters)
            .child(self.new_task_input.clone())
            .child(if rows.is_empty() {
                if no_tasks_at_all {
                    empty_state(
                        &theme,
                        Icon::ListChecks,
                        "No tasks yet",
                        "Type a title above and press Enter. Any task can hold subtasks, notes, files and mapped commits.",
                        None,
                    )
                    .into_any_element()
                } else {
                    empty_state(
                        &theme,
                        Icon::Tag,
                        "No tasks with this tag",
                        "Choose All to see every task again.",
                        None,
                    )
                    .into_any_element()
                }
            } else {
                div()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_color(theme.border_subtle)
                    .children(rows)
                    .into_any_element()
            })
    }

    /// One task row, a flat list row: icon, the title over an "updated" line,
    /// tags and counts, and the status as a tag label at the far right (click
    /// it to cycle). The rest of the row opens the task; row actions appear
    /// while it is hovered. Subtasks are not listed here, only counted; they
    /// live on the task's page.
    fn task_row(
        &mut self,
        task: &Task,
        task_counts: &HashMap<TaskId, (usize, usize, usize)>,
        editing_task_id: Option<TaskId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let id = task.id;

        if editing_task_id == Some(id) {
            if let Some((_, input)) = self.editing_task.as_ref() {
                return div()
                    .px(theme.space_2)
                    .py(theme.space_2)
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(input.clone())
                    .into_any_element();
            }
        }

        let status = task.status;
        let color = status_color(&theme, status);
        let title = task.title.clone();
        let (subtasks, file_count, commit_count) =
            task_counts.get(&id).copied().unwrap_or_default();
        let issue_number = self.state.read(cx).issue_link(id).map(|l| l.number);
        let key = TASK_HOVER_KEY_BASE + id.0 as u64;
        let hovered = self.hovered == Some(key);
        let updated = date::format_date(task.updated_at);
        let subtitle = match subtasks {
            0 => format!("updated {updated}"),
            1 => format!("updated {updated} · 1 subtask"),
            n => format!("updated {updated} · {n} subtasks"),
        };

        div()
            .id(("task", id.0 as u64))
            .relative()
            .flex()
            .items_center()
            .gap(theme.space_3)
            .min_h(px(48.0))
            .px(theme.space_2)
            .py(theme.space_2)
            .border_b_1()
            .border_color(theme.border_subtle)
            .cursor_pointer()
            .when(hovered, |d| d.bg(theme.surface_hover))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                this.set_hover(key, *hovered, cx);
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_task_detail(id, cx);
            }))
            .child(icon(Icon::FileText, 16.0, theme.text_muted))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(
                        div()
                            .t_body()
                            .text_color(if status == TaskStatus::Done {
                                theme.text_secondary
                            } else {
                                theme.text_primary
                            })
                            .truncate()
                            .child(task.title.clone()),
                    )
                    .child(
                        div()
                            .t_small()
                            .t_code()
                            .text_color(theme.text_muted)
                            .child(subtitle),
                    ),
            )
            .children(task.tags.iter().take(3).map(|tag| {
                let tint = crate::theme::label_color(&theme, tag);
                div()
                    .flex_none()
                    .px(theme.space_2)
                    .h(px(20.0))
                    .flex()
                    .items_center()
                    .rounded(theme.radius_sm)
                    .bg(tint.opacity(0.14))
                    .t_small()
                    .text_color(tint)
                    .child(tag.clone())
            }))
            .when(task.tags.len() > 3, |d| {
                d.child(
                    div()
                        .t_small()
                        .t_code()
                        .text_color(theme.text_muted)
                        .child(format!("+{}", task.tags.len() - 3)),
                )
            })
            .children(issue_number.map(|number| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .t_small()
                    .t_code()
                    .text_color(theme.text_muted)
                    .child(icon(Icon::CircleDot, 12.0, theme.text_muted))
                    .child(format!("#{number}"))
            }))
            .when(file_count > 0, |d| {
                d.child(meta_count(&theme, Icon::Paperclip, file_count))
            })
            .when(commit_count > 0, |d| {
                d.child(meta_count(&theme, Icon::GitCommit, commit_count))
            })
            .child(
                div()
                    .id(("task-status", id.0 as u64))
                    .flex_none()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |state, _| {
                            state.cycle_task_status(id);
                        });
                        cx.notify();
                        cx.stop_propagation();
                    }))
                    .child(chip(&theme, status_label(status), color)),
            )
            // Row actions float over the row's right edge instead of taking
            // width from the title.
            .when(hovered, |d| {
                d.child(
                    div()
                        .absolute()
                        .right(px(6.0))
                        .top(px(6.0))
                        .flex()
                        .items_center()
                        .p(px(1.0))
                        .rounded(theme.radius_md)
                        .bg(theme.surface_raised)
                        .border_1()
                        .border_color(theme.border_light)
                        .child(
                            icon_button(
                                &theme,
                                Icon::Plus,
                                ("task-subtask", id.0 as u64),
                                theme.text_primary,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let new_id = this.state.update(cx, |state, cx| {
                                        let new_id = state.create_subtask(id, "New subtask");
                                        cx.notify();
                                        new_id
                                    });
                                    if let Some(new_id) = new_id {
                                        this.start_editing_task(new_id, "New subtask".into(), cx);
                                    }
                                    cx.stop_propagation();
                                },
                            )),
                        )
                        .child(
                            icon_button(
                                &theme,
                                Icon::Pencil,
                                ("task-edit", id.0 as u64),
                                theme.text_primary,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.start_editing_task(id, title.clone().into(), cx);
                                    cx.stop_propagation();
                                },
                            )),
                        )
                        .child(
                            icon_button(
                                &theme,
                                Icon::Trash,
                                ("task-delete", id.0 as u64),
                                theme.danger,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.state.update(cx, |state, cx| {
                                        state.delete_task(id);
                                        cx.notify();
                                    });
                                    cx.stop_propagation();
                                },
                            )),
                        ),
                )
            })
            .into_any_element()
    }

    /// Creates a project-level checklist note, titled from the "new note"
    /// input (or "Todo"), and opens it.
    fn create_project_todo(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let typed = self.new_note_input.read(cx).content.trim().to_string();
        let title = if typed.is_empty() {
            "Todo".into()
        } else {
            typed
        };
        self.new_note_input
            .update(cx, |input, cx| input.reset(window, cx));
        let created = self.state.update(cx, |state, cx| {
            let id = state.create_note_of_kind(None, &title, NoteKind::Todo);
            cx.notify();
            id
        });
        if let Some(id) = created {
            self.open_note(id, title.into(), cx);
        }
    }

    /// The notes tab: note rows, then the "new note" field.
    fn notes_panel(&mut self, notes: Vec<Note>, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let note_count = notes.len();
        let editing_note_id = self.editing_note.as_ref().map(|(id, _)| *id);

        let note_rows: Vec<AnyElement> = notes
            .into_iter()
            .map(|note| {
                let id = note.id;
                if editing_note_id == Some(id) {
                    if let Some((_, input)) = self.editing_note.as_ref() {
                        return div()
                            .py(theme.space_1)
                            .child(input.clone())
                            .into_any_element();
                    }
                }
                let title = note.title.clone();
                let open_title = note.title.clone();
                let key = NOTE_HOVER_KEY_BASE + id.0 as u64;
                let hovered = self.hovered == Some(key);
                div()
                    .id(("note", id.0 as u64))
                    .relative()
                    .flex()
                    .items_center()
                    .gap(theme.space_3)
                    .min_h(px(48.0))
                    .px(theme.space_2)
                    .py(theme.space_2)
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .cursor_pointer()
                    .when(hovered, |d| d.bg(theme.surface_hover))
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        this.set_hover(key, *hovered, cx);
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open_note(id, open_title.clone().into(), cx);
                    }))
                    .child(icon(note_icon(note.kind), 16.0, theme.text_muted))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .t_body()
                                    .text_color(theme.text_primary)
                                    .truncate()
                                    .child(note.title.clone()),
                            )
                            .child(
                                div().t_small().t_code().text_color(theme.text_muted).child(
                                    format!("updated {}", date::format_date(note.updated_at)),
                                ),
                            ),
                    )
                    .when(note.kind != NoteKind::Note, |d| {
                        d.child(chip(&theme, note.kind.label(), theme.text_muted))
                    })
                    // Row actions float over the right edge, like task rows.
                    .when(hovered, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right(px(6.0))
                                .top(px(6.0))
                                .flex()
                                .items_center()
                                .p(px(1.0))
                                .rounded(theme.radius_md)
                                .bg(theme.surface_raised)
                                .border_1()
                                .border_color(theme.border_light)
                                .child(
                                    icon_button(
                                        &theme,
                                        Icon::Pencil,
                                        ("note-edit", id.0 as u64),
                                        theme.text_primary,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.start_editing_note(id, title.clone().into(), cx);
                                            cx.stop_propagation();
                                        },
                                    )),
                                )
                                .child(
                                    icon_button(
                                        &theme,
                                        Icon::Trash,
                                        ("note-delete", id.0 as u64),
                                        theme.danger,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.state.update(cx, |state, cx| {
                                                state.delete_note(id);
                                                cx.notify();
                                            });
                                            cx.stop_propagation();
                                        },
                                    )),
                                ),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        div()
            .flex()
            .flex_col()
            .gap(theme.space_3)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(theme.space_2)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(self.new_note_input.clone()),
                    )
                    .child(
                        button(
                            &theme,
                            "note-new-todo",
                            ButtonKind::Secondary,
                            Some(Icon::ListChecks),
                            "Todo",
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.create_project_todo(window, cx)),
                        ),
                    ),
            )
            .child(if note_count == 0 {
                empty_state(
                    &theme,
                    Icon::FileText,
                    "No notes yet",
                    "Type a title above and press Enter to start a note, or add a Todo checklist.",
                    None,
                )
                .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .border_t_1()
                    .border_color(theme.border_subtle)
                    .children(note_rows)
                    .into_any_element()
            })
    }

    /// Files and repositories.
    fn project_rail(
        &mut self,
        repos: Vec<Repo>,
        repo_link_counts: &HashMap<RepoId, usize>,
        unreadable_repos: &[String],
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let confirm_unlink = self.confirm_unlink_repo;
        let repo_rows: Vec<AnyElement> = repos
            .into_iter()
            .map(|repo: Repo| {
                let id = repo.id;
                let link_count = repo_link_counts.get(&id).copied().unwrap_or(0);
                let confirming = confirm_unlink == Some(id);
                div()
                    .id(("repo", id.0 as u64))
                    .flex()
                    .items_start()
                    .gap(theme.space_2)
                    .px(theme.space_2)
                    .py(theme.space_2)
                    .child(div().mt(px(2.0)).child(icon(Icon::GitBranch, 15.0, theme.text_muted)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .t_body()
                                    .text_color(theme.text_primary)
                                    .truncate()
                                    .child(repo.name.clone()),
                            )
                            .child(
                                div()
                                    .t_small()
                                    .t_code()
                                    .text_color(theme.text_muted)
                                    .truncate()
                                    .child(repo.path.clone()),
                            )
                            .when(confirming, |d| {
                                d.child(
                                    div()
                                        .mt(theme.space_1)
                                        .flex()
                                        .flex_col()
                                        .gap(theme.space_1)
                                        .child(div().t_small().text_color(theme.warning).child(format!(
                                            "{link_count} commit mapping{} will be deleted with this \
                                             repo. Click remove again to confirm.",
                                            if link_count == 1 { "" } else { "s" }
                                        )))
                                        .child(
                                            div()
                                                .id(("repo-unlink-cancel", id.0 as u64))
                                                .t_small()
                                                .t_strong()
                                                .text_color(theme.text_secondary)
                                                .cursor_pointer()
                                                .hover(move |s| s.text_color(theme.text_primary))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.confirm_unlink_repo = None;
                                                    cx.notify();
                                                }))
                                                .child("Cancel"),
                                        ),
                                )
                            }),
                    )
                    .child(
                        icon_button(
                            &theme,
                            Icon::Terminal,
                            ("repo-terminal", id.0 as u64),
                            theme.text_primary,
                        )
                        .on_click(cx.listener({
                            let path = std::path::PathBuf::from(&repo.path);
                            let name = repo.name.clone();
                            move |this, _, window, cx| {
                                this.open_terminal_in(path.clone(), name.clone(), window, cx);
                            }
                        })),
                    )
                    .child(
                        icon_button(
                            &theme,
                            Icon::X,
                            ("repo-unlink", id.0 as u64),
                            theme.danger,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // Mapped commits go with the repo (the database
                            // cascades); ask first.
                            if link_count > 0 && this.confirm_unlink_repo != Some(id) {
                                this.confirm_unlink_repo = Some(id);
                                cx.notify();
                                return;
                            }
                            this.confirm_unlink_repo = None;
                            this.state.update(cx, |state, cx| {
                                state.unlink_repo(id);
                                cx.notify();
                            });
                        })),
                    )
                    .into_any_element()
            })
            .collect();
        let repo_count = repo_rows.len();

        let repos_content = div()
            .flex()
            .flex_col()
            .gap(theme.space_1)
            .children(repo_rows)
            .when(repo_count == 0, |d| {
                d.child(
                    div()
                        .px(theme.space_2)
                        .t_small()
                        .text_color(theme.text_secondary)
                        .child(
                            "Link a git repository to see its history and map commits to tasks.",
                        ),
                )
            })
            .when(!unreadable_repos.is_empty(), |d| {
                d.child(
                    div()
                        .px(theme.space_2)
                        .t_small()
                        .text_color(theme.warning)
                        .child(format!(
                            "Couldn't read history for: {}",
                            unreadable_repos.join(", ")
                        )),
                )
            })
            .child(
                div()
                    .mt(theme.space_1)
                    .flex()
                    .items_center()
                    .gap(theme.space_2)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(self.new_repo_input.clone()),
                    )
                    .child(
                        button(
                            &theme,
                            "browse-repo",
                            ButtonKind::Secondary,
                            Some(Icon::FolderOpen),
                            "Browse",
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.browse_repo(cx))),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap(theme.space_6)
            .child(rail_section(
                &theme,
                "Files",
                None,
                self.project_files.clone(),
            ))
            .child(rail_section(
                &theme,
                "Repositories",
                Some(repo_count),
                repos_content,
            ))
    }
}

impl Root {
    /// With GitHub on, issues sync into the task list: a spinner while the
    /// sync works, otherwise a button that pulls now. Empty when it is off.
    fn sync_status(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let (github_on, pulling) = {
            let sync = self.issue_sync.read(cx);
            (sync.enabled(cx), sync.pulling || sync.busy > 0)
        };
        let status = div().flex().items_center();
        if !github_on {
            return status;
        }
        if pulling {
            return status
                .gap(theme.space_2)
                .t_small()
                .text_color(theme.text_muted)
                .child(crate::ui::spinner(&theme, 14.0, "issue-sync-spin"))
                .child("Syncing");
        }
        status.child(
            icon_button(
                &theme,
                Icon::Refresh,
                "issue-sync-now",
                theme.text_secondary,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.issue_sync.update(cx, |sync, cx| {
                    sync.flush(cx);
                    sync.pull(cx);
                });
            })),
        )
    }
}
