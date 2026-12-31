use eframe::egui::{Label, RichText, ScrollArea, TextStyle, Ui};
use flate2::read::ZlibDecoder;
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Read, Write},
    sync::OnceLock,
};

fn text() -> &'static str {
    static TEXT: OnceLock<String> = OnceLock::new();
    TEXT.get_or_init(|| {
        let data = include_bytes!(concat!(env!("OUT_DIR"), "/notices.zlib"));
        let mut text = String::new();
        ZlibDecoder::new(data.as_slice())
            .read_to_string(&mut text)
            .expect("Invalid embedded notices");
        text
    })
}

pub(crate) fn export(path: Option<&OsStr>) -> io::Result<()> {
    match path {
        Some(path) => File::create_new(path)?.write_all(text().as_bytes()),
        None => io::stdout().lock().write_all(text().as_bytes()),
    }
}

fn source_url(revision: Option<&str>) -> Option<String> {
    let rev = revision?;
    (rev.len() == 40 && rev.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("https://github.com/Luxo-Games/LuXoGit/tree/{rev}"))
}

pub(crate) fn show(ui: &mut Ui) {
    ui.collapsing("LuXoGit source and license", |ui| {
        const LICENSE: &str = include_str!("../../LICENSE");
        ui.label(
            "LuXoGit source code is licensed under the Mozilla Public License 2.0. \
             LUXO Games reserves the name, logo and artwork. See RIGHTS.md in the source tree.",
        );
        if let Some(url) = source_url(option_env!("LUXOGIT_BUILD")) {
            ui.label("Source code for this revision");
            ui.add(Label::new(&url).wrap().selectable(true));
            if ui.button("Copy source URL").clicked() {
                ui.ctx().copy_text(url);
            }
        } else {
            ui.label("Ask your distributor for the source code that matches this build.");
        }
        if ui.button("Copy license").clicked() {
            ui.ctx().copy_text(LICENSE.to_owned());
        }
        ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
            ui.add(Label::new(LICENSE).wrap().selectable(true));
        });
    });
    ui.collapsing("Third-party notices", |ui| {
        if ui.button("Copy all notices").clicked() {
            ui.ctx().copy_text(text().to_owned());
        }
        static LINES: OnceLock<Vec<&str>> = OnceLock::new();
        let lines = LINES.get_or_init(|| text().lines().collect());
        let height = ui.text_style_height(&TextStyle::Monospace);
        ScrollArea::both()
            .max_height(280.0)
            .show_rows(ui, height, lines.len(), |ui, range| {
                for line in &lines[range] {
                    ui.add(Label::new(RichText::new(*line).monospace()).extend());
                }
            });
    });
}

#[test]
fn source_link_requires_a_full_commit_id() {
    let rev = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        source_url(Some(rev)).unwrap(),
        format!("https://github.com/Luxo-Games/LuXoGit/tree/{rev}")
    );
    for build in [
        None,
        Some("main"),
        Some(&rev[..8]),
        Some(&rev.replace('0', "/")),
    ] {
        assert!(source_url(build).is_none());
    }
}
