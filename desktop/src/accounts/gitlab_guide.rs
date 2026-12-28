//! Read-only setup help. Keep the account form alive while the user visits GitLab.
use super::sheet;
use crate::theme::*;
use eframe::egui::*;

const REDIRECT: &str = "http://127.0.0.1/";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Guide {
    Browser,
    Token,
}

impl Guide {
    // The host comes from the same validated instance URL as sign-in.
    pub(super) fn show(self, ctx: &Context, host: Option<&str>) -> Option<Self> {
        let mut next = Some(self);
        let closed = sheet::show(
            ctx,
            "gitlab setup",
            "LuXoGit · Accounts",
            "Set up self-hosted GitLab",
            |ui| {
                if let Some(host) = host {
                    sheet::path(ui, host);
                } else {
                    sheet::note(
                        ui,
                        "Enter your instance URL on the sign-in form for direct links to GitLab.",
                    );
                }
                let pages = [Self::Browser, Self::Token];
                if let Some(index) = sheet::sections(
                    ui,
                    usize::from(self == Self::Token),
                    &["Browser sign-in", "Personal access token"],
                ) {
                    next = Some(pages[index]);
                }
                ui.add_space(4.0);
                match self {
                    Self::Browser => browser(ui, host),
                    Self::Token => token(ui, host),
                }
                if sheet::footer(ui, "Back to sign-in", true, false) == sheet::Reply::Accept {
                    next = None;
                }
            },
        );
        if closed { None } else { next }
    }
}

fn browser(ui: &mut Ui, host: Option<&str>) {
    ui.label("Already registered? Ask your team for this server’s public Application ID. If you can’t register an app, choose Personal access token above.");
    sheet::heading(ui, "1. Add LuXoGit in GitLab");
    ui.label("Go to Edit profile → Access → Applications → Add new application. Name it LuXoGit.");
    if let Some(host) = host {
        ui.hyperlink_to(
            "Open Applications",
            format!("{host}/-/user_settings/applications"),
        );
    }
    sheet::note(
        ui,
        "For a shared registration, an administrator can use Admin → Applications → New application.",
    );

    sheet::heading(ui, "2. Set the redirect URI and scopes");
    ui.horizontal_wrapped(|ui| {
        ui.monospace(REDIRECT);
        if ui.button("Copy URI").clicked() {
            ui.ctx().copy_text(REDIRECT.into());
        }
    });
    sheet::note(
        ui,
        "Include the final slash. GitLab sends the browser back to LuXoGit on this computer.",
    );
    ui.label("Leave Confidential and Trusted off if shown. Select all three scopes.");
    ui.monospace("read_user  read_repository  write_repository");

    sheet::heading(ui, "3. Save and return to LuXoGit");
    ui.label("Save the application. Paste only the Application ID into the sign-in form and choose Browser. Keep the application secret private.");
}

fn token(ui: &mut Ui, host: Option<&str>) {
    ui.label("A personal access token lets you sign in without registering an application or entering an Application ID.");
    sheet::heading(ui, "1. Create a token in GitLab");
    ui.label("Go to Edit profile → Access → Personal access tokens. Choose Legacy token if offered, name it LuXoGit and set an expiry date.");
    if let Some(host) = host {
        ui.hyperlink_to(
            "Open Personal access tokens",
            format!("{host}/-/user_settings/personal_access_tokens"),
        );
    }

    sheet::heading(ui, "2. Choose the access you need");
    for (scope, reason) in [
        ("read_user", "Verify your username"),
        ("read_repository", "Clone, fetch and pull"),
        ("write_repository", "Push changes (optional)"),
        ("read_api", "List private projects (optional)"),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(scope).monospace().color(TEAL));
            ui.label(reason);
        });
    }

    sheet::heading(ui, "3. Return to LuXoGit");
    ui.label("Generate and copy the token. Enter your instance URL and username, then choose Sign in with token or Reconnect with token.");
    sheet::note(
        ui,
        "Paste the token only in Git Credential Manager. Keep it out of the Application ID field and remote URLs.",
    );
}
