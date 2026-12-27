//! Branch details are requested by visible tooltips only. Keep at most one
//! Git reader active for a snapshot, even while tabbing through a long list.
use crate::{session::Job, theme::*};
use chrono::{DateTime, Local};
use eframe::egui::*;
use luxogit_core::{Ref, RefKind, Repository};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};

#[derive(Default)]
struct Cache {
    repo: Weak<Repository>,
    ready: HashMap<String, String>,
    pending: Option<(String, Job<String>)>,
}

fn counts_text(counts: Option<(usize, usize)>) -> String {
    match counts {
        Some((0, 0)) => "Tips match".into(),
        Some((ahead, 0)) => format!("Ahead {ahead}"),
        Some((0, behind)) => format!("Behind {behind}"),
        Some((ahead, behind)) => format!("{ahead} ahead · {behind} behind"),
        None => "Unknown · Fetch to update local history".into(),
    }
}

fn details(repo: &Repository, branch: &Ref) -> String {
    let mut lines = vec![];
    let remote = match branch.kind {
        RefKind::Remote => {
            let mut locals = repo
                .refs
                .iter()
                .filter(|r| r.kind == RefKind::Local && r.upstream.as_ref() == Some(&branch.name));
            if let Some(local) = locals.next() {
                if locals.next().is_none() {
                    lines.push(format!("From {}", local.name));
                    lines.push(counts_text(repo.tracking_counts(local)));
                } else {
                    lines.push("Tracked by multiple local branches".into());
                }
            }
            branch
        }
        RefKind::Local => {
            let Some(name) = &branch.upstream else {
                return "No upstream configured".into();
            };
            let Some(upstream) = repo.refs.iter().find(|r| r.name == *name) else {
                return "Unknown · Upstream missing\nFetch to update remote branches".into();
            };
            lines.push(counts_text(repo.tracking_counts(branch)));
            if upstream.kind != RefKind::Remote {
                return lines.join("\n");
            }
            upstream
        }
        RefKind::Tag => return String::new(),
    };
    let fetched = repo
        .recorded_fetch(remote)
        .and_then(|secs| DateTime::from_timestamp(secs, 0))
        .map(|date| {
            format!(
                "Last recorded fetch · {}",
                date.with_timezone(&Local).format("%Y-%m-%d %H:%M")
            )
        })
        .unwrap_or_else(|| "Last fetched · Unknown".into());
    lines.push(fetched);
    lines.join("\n")
}

fn load(ctx: &Context, repo: &Arc<Repository>, branch: &Ref) -> Option<String> {
    let data = ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(Id::new("branch details"))
            .clone()
    });
    let mut cache = data.lock().ok()?;
    let snapshot = Arc::downgrade(repo);
    if !cache.repo.ptr_eq(&snapshot) {
        *cache = Cache {
            repo: snapshot,
            ..Default::default()
        };
    }
    if let Some((name, job)) = &cache.pending
        && let Some(result) = job.poll()
    {
        let name = name.clone();
        cache.pending = None;
        cache.ready.insert(
            name,
            result.unwrap_or_else(|_| "Tracking status unavailable".into()),
        );
    }
    if let Some(text) = cache.ready.get(&branch.name) {
        return Some(text.clone());
    }
    if cache.pending.is_none() {
        let worker = repo.clone();
        let target = branch.clone();
        cache.pending = Some((
            branch.name.clone(),
            Job::spawn(ctx, move || Ok(details(&worker, &target))),
        ));
    }
    None
}

pub(super) fn describe(
    hit: Response,
    repo: &Arc<Repository>,
    r: &Ref,
    checked: bool,
    paired: bool,
    image: Option<TextureId>,
) -> Response {
    let owner = image.and_then(|id| super::owners::description(&hit.ctx, id));
    let kind = match r.kind {
        RefKind::Local if checked => "Local branch · Checked out",
        RefKind::Local => "Local branch",
        RefKind::Remote => "Remote-tracking branch",
        RefKind::Tag => "Tag",
    };
    let hint = match r.kind {
        RefKind::Local if checked => "Drag to compare, merge or rebase",
        RefKind::Local => "Double-click to check out",
        RefKind::Remote => "Double-click to track this remote branch",
        RefKind::Tag => "Double-click for checkout options",
    };
    let mut status = None;
    if hit.enabled()
        && (hit.has_focus() || hit.hovered())
        && !Popup::is_any_open(&hit.ctx)
        && hit.ctx.input(|i| {
            !i.pointer.any_down()
                && i.raw_scroll_delta == Vec2::ZERO
                && i.smooth_scroll_delta == Vec2::ZERO
        })
    {
        let tooltip = if hit.has_focus() && !hit.hovered() {
            Tooltip::for_widget(&hit)
        } else {
            Tooltip::for_enabled(&hit)
        };
        tooltip.show(|ui| {
            ui.set_max_width(360.);
            ui.label(RichText::new(&r.name).font(bold(14.)).color(INK));
            ui.colored_label(if checked { GREEN } else { MUTED }, kind);
            if let Some(owner) = &owner {
                ui.colored_label(TEXT, owner);
            }
            if let Some(name) = &r.upstream {
                ui.label(format!("Tracks {name}"));
            }
            if r.kind == RefKind::Remote || r.upstream.is_some() {
                if let Some(info) = load(ui.ctx(), repo, r) {
                    for line in info.lines() {
                        let color = if line.starts_with("Unknown") {
                            AMBER
                        } else if line.starts_with("Last ") {
                            MUTED
                        } else {
                            TEAL
                        };
                        ui.colored_label(color, line);
                    }
                    status = Some(info);
                } else {
                    ui.colored_label(
                        MUTED,
                        if paired {
                            "Tips match · Checking fetch history…"
                        } else {
                            "Checking local history…"
                        },
                    );
                }
            } else if r.kind == RefKind::Local {
                ui.colored_label(MUTED, "No upstream configured");
            }
            ui.separator();
            ui.label(
                RichText::new(format!("{hint} · Shift+F10 for actions"))
                    .color(MUTED)
                    .size(12.),
            );
        });
    }
    hit.widget_info(|| {
        let mut summary = format!("{} · {kind}", r.name);
        if let Some(owner) = &owner {
            summary.push_str(&format!("\n{owner}"));
        }
        if let Some(upstream) = &r.upstream {
            summary.push_str(&format!("\nTracks {upstream}"));
            if paired && status.is_none() {
                summary.push_str(" · Tips match");
            }
        } else if r.kind == RefKind::Local {
            summary.push_str("\nNo upstream configured");
        }
        if let Some(info) = &status {
            summary.push('\n');
            summary.push_str(info);
        }
        WidgetInfo::labeled(WidgetType::Button, hit.enabled(), &summary)
    });
    hit.on_hover_cursor(CursorIcon::Grab)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_from_the_local_perspective_and_keep_unknown_distinct() {
        assert_eq!(counts_text(Some((0, 0))), "Tips match");
        assert_eq!(counts_text(Some((2, 0))), "Ahead 2");
        assert_eq!(counts_text(Some((0, 1))), "Behind 1");
        assert_eq!(counts_text(Some((2, 1))), "2 ahead · 1 behind");
        assert!(counts_text(None).starts_with("Unknown"));
    }

    #[test]
    fn missing_upstream_is_distinct_from_an_untracked_local() {
        let local = Ref {
            kind: RefKind::Local,
            name: "refs/heads/main".into(),
            tip: "a".repeat(40),
            upstream: Some("refs/remotes/origin/trunk".into()),
        };
        let repo = Repository {
            root: Default::default(),
            branch: Some(local.name.clone()),
            head: Some(local.tip.clone()),
            refs: vec![local.clone()],
        };
        assert!(details(&repo, &local).starts_with("Unknown · Upstream missing"));
        let untracked = Ref {
            upstream: None,
            ..local
        };
        assert_eq!(details(&repo, &untracked), "No upstream configured");
    }
}
