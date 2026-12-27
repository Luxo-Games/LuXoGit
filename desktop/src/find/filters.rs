use super::*;
use chrono::NaiveDate;
use luxogit_core::explore::Filters;

#[derive(Default)]
pub(super) struct Fields {
    pub open: bool,
    path: String,
    patch: String,
    since: String,
    until: String,
}

impl Fields {
    pub fn active(&self) -> bool {
        [&self.path, &self.patch, &self.since, &self.until]
            .iter()
            .any(|s| !s.is_empty())
    }

    pub fn parse(&self) -> Result<Filters, &'static str> {
        fn day(s: &str) -> Result<Option<i64>, &'static str> {
            if s.is_empty() {
                return Ok(None);
            }
            NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
                .ok()
                .and_then(|date| date.and_hms_opt(0, 0, 0))
                .map(|midnight| midnight.and_utc().timestamp())
                .filter(|timestamp| *timestamp >= 0)
                .map(Some)
                .ok_or("Use a valid date from 1970 onward in YYYY-MM-DD format.")
        }
        let path = (!self.path.is_empty()).then(|| {
            if cfg!(windows) {
                self.path.replace('\\', "/").into()
            } else {
                self.path.clone().into()
            }
        });
        Ok(Filters {
            since: day(&self.since)?,
            until: day(&self.until)?.map(|midnight| midnight + 86399),
            path,
            patch: self.patch.clone(),
        })
    }
}

impl Dialog {
    pub(super) fn advanced(&mut self, ui: &mut Ui, repo: &Arc<Repository>) -> bool {
        let f = &mut self.filters;
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            let label = if f.open {
                "Hide filters"
            } else if f.active() {
                "Filters applied"
            } else {
                "Filters"
            };
            if ui.selectable_label(f.open || f.active(), label).clicked() {
                f.open = !f.open;
            }
            if f.active() && ui.small_button("Clear filters").clicked() {
                *f = Fields {
                    open: f.open,
                    ..Default::default()
                };
                changed = true;
            }
            if ui
                .button("Reflog")
                .on_hover_text("Find earlier HEAD positions and recover a local branch")
                .clicked()
            {
                self.reflog = Some(reflog::Viewer::load(ui.ctx(), repo.clone()));
            }
        });
        if f.open {
            let width = ((ui.available_width() - 115.) / 2.).clamp(98., 150.);
            ui.horizontal_wrapped(|ui| {
                ui.label("From");
                changed |= ui
                    .add(
                        TextEdit::singleline(&mut f.since)
                            .id_salt("commit since")
                            .hint_text("YYYY-MM-DD")
                            .desired_width(width),
                    )
                    .changed();
                ui.label("through");
                changed |= ui
                    .add(
                        TextEdit::singleline(&mut f.until)
                            .id_salt("commit until")
                            .hint_text("YYYY-MM-DD")
                            .desired_width(width),
                    )
                    .changed();
                ui.colored_label(MUTED, "UTC");
            });
            changed |= ui
                .add(
                    TextEdit::singleline(&mut f.path)
                        .id_salt("commit path")
                        .hint_text("File or folder from repository root")
                        .desired_width(f32::INFINITY),
                )
                .changed();
            changed |= ui
                .add(
                    TextEdit::singleline(&mut f.patch)
                        .id_salt("commit patch")
                        .hint_text("Literal text added or removed · case sensitive")
                        .desired_width(f32::INFINITY),
                )
                .changed();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn date_bounds_cover_the_entire_utc_day() {
        let mut f = Fields {
            since: "2024-02-29".into(),
            until: "2024-02-29".into(),
            ..Default::default()
        };
        let parsed = f.parse().unwrap();
        assert_eq!(parsed.until.unwrap() - parsed.since.unwrap(), 86399);
        f.since = "2023-02-29".into();
        assert!(f.parse().is_err());
    }
}
