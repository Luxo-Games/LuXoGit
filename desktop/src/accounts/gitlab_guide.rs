//! Read-only setup help. Keep the account form alive while the user visits GitLab.
use super::sheet::{self, ACCENT_BG, pair, step, step_heading as heading};
use crate::theme::*;
use eframe::egui::*;

const REDIRECT: &str = "http://127.0.0.1/";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum GitLabMethod {
    #[default]
    Browser,
    Token,
}

impl GitLabMethod {
    pub(super) fn tabs(self, ui: &mut Ui) -> Option<Self> {
        let labels = if ui.available_width() < 280.0 {
            ["Browser", "Token"]
        } else {
            ["Browser sign-in", "Personal access token"]
        };
        sheet::sections(ui, usize::from(self == Self::Token), &labels)
            .map(|index| [Self::Browser, Self::Token][index])
    }

    // The host comes from the same validated instance URL as sign-in.
    pub(super) fn guide(&mut self, ctx: &Context, host: Option<&str>) -> bool {
        let mut closed = false;
        let modal = sheet::modal(ctx, Id::new("gitlab setup")).show(ctx, |ui| {
            if sheet::account_header(
                ui,
                "Set up self-hosted GitLab",
                host.unwrap_or("Add your GitLab URL for direct links."),
            ) {
                closed = true;
            }
            ui.add_space(8.0);
            if let Some(method) = self.tabs(ui) {
                *self = method;
            }
            sheet::account_body(ui, ("setup steps", *self == Self::Token), |ui| match self {
                Self::Browser => browser(ui, host),
                Self::Token => token(ui, host),
            });
            if sheet::footer(ui, "Back to sign-in", true, false) == sheet::Reply::Accept {
                closed = true;
            }
        });
        !closed && !modal.should_close()
    }
}

fn start(ui: &mut Ui, host: Option<&str>, method: GitLabMethod) {
    let (title, page, path) = match method {
        GitLabMethod::Browser => ("Add LuXoGit to GitLab", "applications", "Applications"),
        GitLabMethod::Token => (
            "Create a personal access token",
            "personal_access_tokens",
            "Personal access tokens",
        ),
    };
    let title = |ui: &mut Ui| heading(ui, title);
    let route = format!("Edit profile → Access → {path}");
    if let Some(host) = host {
        let url = format!("{host}/-/user_settings/{page}");
        pair(ui, 445.0, title, |ui| {
            let button = Button::new(
                RichText::new(format!("Open {path}"))
                    .font(bold(13.0))
                    .color(TEAL),
            )
            .right_text(RichText::new("↗").color(TEAL))
            .fill(ACCENT_BG)
            .corner_radius(6)
            .stroke(Stroke::NONE);
            if ui
                .add(button)
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("{route}\n{url}"))
                .clicked()
            {
                ui.ctx().open_url(OpenUrl::new_tab(url));
            }
        });
    } else {
        title(ui);
        ui.colored_label(TEAL, route);
    }
}

// Emphasize GitLab and LuXoGit control names while keeping the sentence wrappable.
fn instruction(ui: &mut Ui, sentence: &str) {
    let mut line = text::LayoutJob::default();
    for (i, part) in sentence.split("**").enumerate() {
        let (font, color) = if i % 2 == 0 {
            (FontId::proportional(13.0), TEXT)
        } else {
            (bold(13.0), INK)
        };
        line.append(part, 0.0, TextFormat::simple(font, color));
    }
    ui.label(line);
}

fn browser(ui: &mut Ui, host: Option<&str>) {
    step(ui, 1, 3, |ui| {
        start(ui, host, GitLabMethod::Browser);
        ui.label("Already have your team’s Application ID? Skip to step 3.");
        instruction(
            ui,
            "Choose **Add new application** and name it **LuXoGit**.",
        );
        sheet::note(
            ui,
            "Admins can register it for everyone under Admin → Applications → New application.",
        );
    });
    step(ui, 2, 3, |ui| {
        heading(ui, "Set the redirect URI and permissions");
        ui.label(
            "Paste this address, including the final slash, so GitLab can return you to LuXoGit.",
        );
        redirect(ui);
        instruction(
            ui,
            "Leave **Confidential** and **Trusted** off. Select these three scopes.",
        );
        permissions(ui, GitLabMethod::Browser);
    });
    step(ui, 3, 3, |ui| {
        heading(ui, "Sign in with your Application ID");
        instruction(
            ui,
            "Save the app. Paste its **Application ID** into LuXoGit and choose **Continue in browser**.",
        );
        sheet::note(
            ui,
            "Only the public ID is needed. Keep the application secret private.",
        );
    });
}

fn token(ui: &mut Ui, host: Option<&str>) {
    step(ui, 1, 3, |ui| {
        start(ui, host, GitLabMethod::Token);
        ui.label("Skip app registration and leave the Application ID blank.");
        instruction(
            ui,
            "Choose **Legacy token** if offered. Name it **LuXoGit** and set an expiry date.",
        );
    });
    step(ui, 2, 3, |ui| {
        heading(ui, "Choose your permissions");
        ui.label("Select the first two scopes. Add the others only if you need them.");
        permissions(ui, GitLabMethod::Token);
    });
    step(ui, 3, 3, |ui| {
        heading(ui, "Sign in with your token");
        ui.label("Generate and copy the token. Enter your GitLab URL and username in LuXoGit.");
        instruction(
            ui,
            "Choose **Sign in with token** or **Reconnect with token**.",
        );
        sheet::note(
            ui,
            "Paste the token only in Git Credential Manager. Keep it out of remote URLs.",
        );
    });
}

fn redirect(ui: &mut Ui) {
    let key = ui.id().with("redirect copied");
    let now = ui.input(|input| input.time);
    let copied = ui.data(|d| d.get_temp::<f64>(key).is_some_and(|until| now < until));
    Frame::new()
        .fill(INPUT)
        .corner_radius(6)
        .inner_margin(Margin {
            left: 12,
            right: 5,
            top: 5,
            bottom: 5,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().interact_size.y = 32.0;
            pair(
                ui,
                230.0,
                |ui| {
                    ui.label(RichText::new(REDIRECT).monospace().color(INK));
                },
                |ui| {
                    let label = if copied { "Copied!" } else { "Copy URI" };
                    if sheet::action(ui, label).clicked() {
                        ui.ctx().copy_text(REDIRECT.into());
                        ui.data_mut(|d| d.insert_temp(key, now + 2.0));
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs(2));
                    }
                },
            );
        });
}

fn permissions(ui: &mut Ui, method: GitLabMethod) {
    let token = method == GitLabMethod::Token;
    Frame::new()
        .fill(PANEL)
        .corner_radius(7)
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.spacing_mut().interact_size.y = 27.0;
            let common = [
                ("read_user", "Verify your identity", false),
                ("read_repository", "Clone, fetch and pull", false),
                ("write_repository", "Push changes", token),
            ];
            let extra = token.then_some(("read_api", "List private projects", true));
            for (index, (scope, reason, optional)) in common.into_iter().chain(extra).enumerate() {
                if index > 0 {
                    ui.add(Separator::default().spacing(2.0));
                }
                pair(
                    ui,
                    285.0,
                    |ui| {
                        ui.label(reason);
                        if optional {
                            sheet::note(ui, "Optional");
                        }
                    },
                    |ui| {
                        ui.label(
                            RichText::new(scope)
                                .monospace()
                                .color(Color32::from_rgb(151, 207, 204)),
                        );
                    },
                );
            }
        });
}
