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

pub(crate) fn show(ui: &mut Ui) {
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
