//! Read-only setup help. Keep the account form alive while the user visits GitLab.
use super::sheet;
use crate::{icons, theme::*};
use eframe::egui::*;

const REDIRECT: &str = "http://127.0.0.1/";
const ACCENT_BG: Color32 = Color32::from_rgb(32, 63, 62);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Guide {
    Browser,
    Token,
}

impl Guide {
    // The host comes from the same validated instance URL as sign-in.
    pub(super) fn show(self, ctx: &Context, host: Option<&str>) -> Option<Self> {
        let area = ctx.content_rect().size();
        let mut next = Some(self);
        let modal = sheet::modal(ctx, Id::new("gitlab setup")).show(ctx, |ui| {
            ui.set_width((area.x - 64.0).clamp(200.0, 546.0));
            ui.set_max_height((area.y - 64.0).max(204.0));
            sheet::style(ui);
            if header(ui, host) {
                next = None;
            }
            ui.add_space(8.0);
            let labels = if ui.available_width() < 280.0 {
                ["Browser", "Token"]
            } else {
                ["Browser sign-in", "Personal access token"]
            };
            if let Some(index) = sheet::sections(ui, usize::from(self == Self::Token), &labels) {
                next = Some([Self::Browser, Self::Token][index]);
            }

            // Only the steps scroll, so switching methods and returning to the form stay in reach.
            ScrollArea::vertical()
                .id_salt(("setup steps", self == Self::Token))
                .max_height((ui.available_height() - 64.0).max(50.0))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    match self {
                        Self::Browser => browser(ui, host),
                        Self::Token => token(ui, host),
                    }
                });
            if sheet::footer(ui, "Back to sign-in", true, false) == sheet::Reply::Accept {
                next = None;
            }
        });
        if modal.should_close() { None } else { next }
    }
}

fn header(ui: &mut Ui, host: Option<&str>) -> bool {
    let compact = ui.available_width() < 325.0;
    ui.horizontal(|ui| {
        if !compact {
            let (tile, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            ui.painter().rect_filled(tile, 12, ACCENT_BG);
            icons::paint(ui, "Remote", tile.center(), 27.0, TEAL);
            ui.add_space(4.0);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let close = icons::button(ui, "Close", "Close", false).clicked();
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(
                    RichText::new("Set up self-hosted GitLab")
                        .font(bold(if compact { 16.0 } else { 20.0 }))
                        .color(INK),
                );
                if let Some(host) = host {
                    ui.add(Label::new(RichText::new(host).color(MUTED)).truncate())
                        .on_hover_text(host);
                } else {
                    sheet::note(ui, "Add your GitLab URL for direct links.");
                }
            });
            close
        })
        .inner
    })
    .inner
}

fn step(ui: &mut Ui, number: u8, body: impl FnOnce(&mut Ui)) {
    let row = ui.horizontal_top(|ui| {
        let (marker, _) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
        let center = marker.center();
        ui.painter().circle_filled(center, 13.0, ACCENT_BG);
        ui.painter()
            .text(center, Align2::CENTER_CENTER, number, bold(14.0), TEAL);
        ui.add_space(4.0);
        ui.vertical(body);
        center
    });
    if number < 3 {
        ui.add_space(14.0);
        let p = row.inner;
        ui.painter()
            .vline(p.x, p.y + 17.0..=ui.cursor().top() - 4.0, (1.0, LINE));
    }
}

fn heading(ui: &mut Ui, title: &str) {
    ui.add(Label::new(RichText::new(title).font(bold(15.0)).color(INK)).wrap());
}

// Keep the control beside its label, or stack the pair on narrow screens.
fn pair(ui: &mut Ui, min_width: f32, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    if ui.available_width() < min_width {
        ui.horizontal_wrapped(left);
        right(ui);
    } else {
        ui.horizontal(|ui| {
            left(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), right);
        });
    }
}

fn start(ui: &mut Ui, host: Option<&str>, method: Guide) {
    let (title, page, path) = match method {
        Guide::Browser => ("Add LuXoGit to GitLab", "applications", "Applications"),
        Guide::Token => (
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
    step(ui, 1, |ui| {
        start(ui, host, Guide::Browser);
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
    step(ui, 2, |ui| {
        heading(ui, "Set the redirect URI and permissions");
        ui.label(
            "Paste this address, including the final slash, so GitLab can return you to LuXoGit.",
        );
        redirect(ui);
        instruction(
            ui,
            "Leave **Confidential** and **Trusted** off. Select these three scopes.",
        );
        permissions(ui, Guide::Browser);
    });
    step(ui, 3, |ui| {
        heading(ui, "Sign in with your Application ID");
        instruction(
            ui,
            "Save the app. Paste its **Application ID** into LuXoGit and choose **Browser**.",
        );
        sheet::note(
            ui,
            "Only the public ID is needed. Keep the application secret private.",
        );
    });
}

fn token(ui: &mut Ui, host: Option<&str>) {
    step(ui, 1, |ui| {
        start(ui, host, Guide::Token);
        ui.label("Skip app registration and leave the Application ID blank.");
        instruction(
            ui,
            "Choose **Legacy token** if offered. Name it **LuXoGit** and set an expiry date.",
        );
    });
    step(ui, 2, |ui| {
        heading(ui, "Choose your permissions");
        ui.label("Select the first two scopes. Add the others only if you need them.");
        permissions(ui, Guide::Token);
    });
    step(ui, 3, |ui| {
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

fn permissions(ui: &mut Ui, method: Guide) {
    let token = method == Guide::Token;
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
