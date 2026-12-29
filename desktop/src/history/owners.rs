//! Local thumbnails for remote repositories. Only explicitly chosen bytes are
//! decoded. A saved thumbnail never causes file access or a hosting request.
use crate::{Session, icons, session::Job, theme::*};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui::*;
use image::{ImageFormat, ImageReader, Limits, imageops::FilterType};
use luxogit_core::{Ref, RefKind};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const SIDE: usize = 40;
const MAX_INPUT: usize = 4 * 1024 * 1024;
const MAX_SAVED: usize = 128;
const BAD_IMAGE: &str = "Choose a PNG or JPEG up to 4 MiB and 2048 × 2048 pixels.";

pub type Images = BTreeMap<PathBuf, BTreeMap<String, Saved>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    endpoint: String,
    owner: Option<String>,
    pixels: String,
}

fn local(path: &Path) -> io::Result<Vec<u8>> {
    #[cfg(windows)]
    let disk = {
        use std::path::{Component, Prefix};
        matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    };
    #[cfg(not(windows))]
    let disk = true;
    if !path.is_absolute() || !disk {
        return Err(io::Error::other("Choose a local image file."));
    }
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > MAX_INPUT as u64 {
        return Err(io::Error::other(BAD_IMAGE));
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_INPUT as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn thumbnail(bytes: &[u8]) -> io::Result<Vec<u8>> {
    if bytes.len() > MAX_INPUT {
        return Err(io::Error::other(BAD_IMAGE));
    }
    let Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg)) = image::guess_format(bytes) else {
        return Err(io::Error::other(BAD_IMAGE));
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(48 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|_| io::Error::other(BAD_IMAGE))?;
    let side = image.width().min(image.height());
    let mut rgba = image
        .crop_imm(
            (image.width() - side) / 2,
            (image.height() - side) / 2,
            side,
            side,
        )
        .resize_exact(SIDE as u32, SIDE as u32, FilterType::Triangle)
        .into_rgba8();
    let radius = SIDE as f32 * 0.5;
    for (x, y, pixel) in rgba.enumerate_pixels_mut() {
        let d = (x as f32 + 0.5 - radius).hypot(y as f32 + 0.5 - radius);
        pixel[3] = (pixel[3] as f32 * (radius + 0.5 - d).clamp(0., 1.)) as u8;
        if pixel[3] == 0 {
            pixel.0 = [0; 4];
        }
    }
    if !rgba.pixels().any(|p| p[3] > 0) {
        return Err(io::Error::other("The owner image is fully transparent."));
    }
    Ok(rgba.into_raw())
}

struct Badge {
    texture: TextureHandle,
    endpoint: String,
    owner: Option<String>,
}

impl Badge {
    fn new(ctx: &Context, saved: &Saved, pixels: &[u8]) -> Self {
        Self {
            texture: ctx.load_texture(
                "Repository owner",
                ColorImage::from_rgba_unmultiplied([SIDE, SIDE], pixels),
                TextureOptions::LINEAR,
            ),
            endpoint: saved.endpoint.clone(),
            owner: saved.owner.clone(),
        }
    }
}

struct Pending {
    root: PathBuf,
    remote: String,
    endpoint: String,
    owner: Option<String>,
    job: Job<Vec<u8>>,
}

#[derive(Default)]
struct Cache {
    loaded: bool,
    badges: BTreeMap<PathBuf, BTreeMap<String, Badge>>,
    pending: Option<Pending>,
    clear: Option<(PathBuf, String)>,
}

fn cache(ctx: &Context) -> Arc<Mutex<Cache>> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Arc<Mutex<Cache>>>(Id::new("remote owners"))
            .clone()
    })
}

// Scope textures to the worktree and exact checked remote endpoint. A newly
// configured origin must not silently inherit its predecessor's identity.
fn lookup(ctx: &Context, root: &Path, remote: &str, endpoint: &str) -> Option<TextureId> {
    let store = cache(ctx);
    let state = store.lock().ok()?;
    let badge = state.badges.get(root)?.get(remote)?;
    (badge.endpoint == endpoint).then(|| badge.texture.id())
}

// Both the remote and branch may contain slashes. If two configured fetch
// prefixes overlap, the local ref alone cannot identify its owner.
fn unique_remote(name: &str, known: impl Fn(&str) -> bool) -> Option<&str> {
    let mut prefixes = name
        .match_indices('/')
        .map(|(i, _)| &name[..i])
        .filter(|r| known(r));
    let remote = prefixes.next()?;
    prefixes.next().is_none().then_some(remote)
}

pub(super) fn for_ref(
    ctx: &Context,
    root: &Path,
    sync: &crate::sync::SyncView,
    r: &Ref,
    paired: bool,
) -> Option<TextureId> {
    let name = match r.kind {
        RefKind::Remote => r.short(),
        RefKind::Local if paired => r.upstream.as_ref()?.strip_prefix("refs/remotes/")?,
        _ => return None,
    };
    let remote = unique_remote(name, |r| sync.remote_endpoint(r).is_some())?;
    lookup(ctx, root, remote, sync.remote_endpoint(remote)?)
}

pub(super) fn description(ctx: &Context, id: TextureId) -> Option<String> {
    let store = cache(ctx);
    let state = store.lock().ok()?;
    state
        .badges
        .values()
        .flat_map(|group| group.values())
        .find(|b| b.texture.id() == id)
        .map(|b| {
            b.owner.as_ref().map_or_else(
                || "Owner image chosen locally".into(),
                |name| format!("Owned by {name}"),
            )
        })
}

pub(super) fn paint(p: &Painter, id: Option<TextureId>, center: Pos2, size: f32, color: Color32) {
    if let Some(id) = id {
        p.image(
            id,
            Rect::from_center_size(center, Vec2::splat(size)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
    } else {
        icons::draw(p, "Remote", center, size, color);
    }
}

fn start(
    ctx: &Context,
    root: &Path,
    remote: &str,
    endpoint: &str,
    owner: Option<String>,
    source: impl FnOnce() -> io::Result<Vec<u8>> + Send + 'static,
) -> Result<(), String> {
    let store = cache(ctx);
    let mut state = store.lock().map_err(|_| "Owner images unavailable.")?;
    if state.pending.is_some() {
        return Err("An owner image is already loading.".into());
    }
    state.pending = Some(Pending {
        root: root.to_owned(),
        remote: remote.to_owned(),
        endpoint: endpoint.to_owned(),
        owner,
        job: Job::spawn(ctx, move || thumbnail(&source()?)),
    });
    Ok(())
}

/// For an explicit provider action. Capture this endpoint and owner at request
/// time, so that a tab change during the read cannot reassign the image.
pub fn import(
    ctx: &Context,
    root: &Path,
    remote: &str,
    endpoint: &str,
    owner: &str,
    bytes: Vec<u8>,
) -> Result<(), String> {
    if bytes.len() > MAX_INPUT {
        return Err(BAD_IMAGE.into());
    }
    if owner.trim().is_empty() || owner.chars().any(char::is_control) || owner.len() > 256 {
        return Err("No usable repository owner name.".into());
    }
    start(
        ctx,
        root,
        remote,
        endpoint,
        Some(owner.to_owned()),
        move || Ok(bytes),
    )
}

fn remove<T>(map: &mut BTreeMap<PathBuf, BTreeMap<String, T>>, root: &Path, name: &str) {
    if let Some(group) = map.get_mut(root) {
        group.remove(name);
        if group.is_empty() {
            map.remove(root);
        }
    }
}

pub fn reset(ctx: &Context) {
    if let Ok(mut state) = cache(ctx).lock() {
        *state = Cache::default();
    }
}

pub fn update(ctx: &Context, images: &mut Images) -> Option<String> {
    let store = cache(ctx);
    let mut state = store.lock().ok()?;
    if !state.loaded {
        state.loaded = true;
        // The profile contains only fixed-size, already cropped RGBA thumbnails.
        let saved = images
            .iter()
            .flat_map(|(root, group)| group.iter().map(move |(name, s)| (root, name, s)));
        for (root, name, saved) in saved.take(MAX_SAVED) {
            if saved.pixels.len() <= SIDE * SIDE * 6
                && let Ok(pixels) = STANDARD.decode(&saved.pixels)
                && pixels.len() == SIDE * SIDE * 4
                && pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0)
            {
                state
                    .badges
                    .entry(root.clone())
                    .or_default()
                    .insert(name.clone(), Badge::new(ctx, saved, &pixels));
            }
        }
    }
    if let Some((root, name)) = state.clear.take() {
        remove(&mut state.badges, &root, &name);
        remove(images, &root, &name);
    }
    let result = state.pending.as_ref()?.job.poll()?;
    let Pending {
        root,
        remote,
        endpoint,
        owner,
        ..
    } = state.pending.take()?;
    let pixels = match result {
        Ok(pixels) => pixels,
        Err(e) => {
            // A confirmed change of owner invalidates the old provider image
            // even if decoding its replacement failed. Keep manual choices.
            if let Some(new) = owner.as_ref()
                && let Some(previous) = images.get(&root).and_then(|group| group.get(&remote))
                && previous.endpoint == endpoint
                && previous.owner.as_ref().is_some_and(|old| old != new)
            {
                remove(&mut state.badges, &root, &remote);
                remove(images, &root, &remote);
            }
            return Some(format!("Couldn't load the owner image for {remote}. {e}"));
        }
    };
    if !images
        .get(&root)
        .is_some_and(|group| group.contains_key(&remote))
        && images.values().map(BTreeMap::len).sum::<usize>() >= MAX_SAVED
    {
        return Some("Clear a saved owner image before adding another.".into());
    }
    let saved = Saved {
        endpoint,
        owner,
        pixels: STANDARD.encode(&pixels),
    };
    state
        .badges
        .entry(root.clone())
        .or_default()
        .insert(remote.clone(), Badge::new(ctx, &saved, &pixels));
    images.entry(root).or_default().insert(remote, saved);
    None
}

pub(super) fn header(ui: &mut Ui, hit: &Response, rect: Rect, session: &mut Session, name: &str) {
    let root = &session.repo.root;
    let endpoint = session.sync.remote_endpoint(name);
    let id = endpoint.and_then(|url| lookup(ui.ctx(), root, name, url));
    let owner = id.and_then(|id| description(ui.ctx(), id));
    paint(
        ui.painter(),
        id,
        rect.left_center() + vec2(21., 0.),
        19.,
        TEXT,
    );
    let tip = format!(
        "{}\n{}\nShift+F10 for remote options",
        endpoint.unwrap_or("Remote address unavailable"),
        owner.as_deref().unwrap_or("No owner image")
    );
    hit.clone().on_hover_text(&tip);
    if hit.has_focus() && !hit.hovered() && !Popup::is_any_open(ui.ctx()) {
        hit.show_tooltip_text(&tip);
    }
    let more_rect = Rect::from_center_size(rect.right_center() + vec2(14., 0.), vec2(26., 28.));
    let more = ui
        .interact(more_rect, hit.id.with("owner"), Sense::click())
        .on_hover_text("Owner image options");
    more.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Button,
            more.enabled(),
            format!("Owner image for {name}"),
        )
    });
    if more.hovered() || more.has_focus() {
        ui.painter().rect_filled(more_rect, 4, LINE);
    }
    icons::paint(
        ui,
        "More",
        more_rect.center(),
        17.,
        if more.hovered() { INK } else { MUTED },
    );
    let open = hit.secondary_clicked()
        || (hit.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F10)));
    let contents = |ui: &mut Ui| {
        ui.set_width(229.);
        if ui.button("Prune stale branches…").clicked()
            && let Some(r) =
                session.repo.refs.iter().find(|r| {
                    r.kind == RefKind::Remote && r.short().starts_with(&format!("{name}/"))
                })
        {
            session.branches.manage(
                ui.ctx(),
                &session.repo,
                crate::branches::admin::Action::Prune,
                r.clone(),
                hit.id,
            );
            ui.close();
        }
        ui.separator();
        ui.label(RichText::new(format!("Owner image · {name}")).font(bold(14.)));
        if let Some(owner) = owner {
            ui.colored_label(MUTED, owner);
        }
        let (busy, saved) = cache(ui.ctx()).lock().map_or((true, false), |c| {
            (
                c.pending.is_some(),
                c.badges
                    .get(root)
                    .is_some_and(|group| group.contains_key(name)),
            )
        });
        if saved && id.is_none() {
            ui.colored_label(
                MUTED,
                "The saved image is hidden because the remote address no longer matches.",
            );
        }
        if let Some(endpoint) = endpoint {
            ui.label(
                RichText::new(
                    "Choose a PNG or JPEG up to 4 MiB. Only a thumbnail is kept on this computer.",
                )
                .size(12.)
                .color(MUTED),
            );
            ui.separator();
            let title = if busy {
                "Loading image…"
            } else if id.is_some() {
                "Replace owner image…"
            } else {
                "Choose owner image…"
            };
            if ui.add_enabled(!busy, Button::new(title)).clicked() {
                ui.close();
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose an owner image")
                    .add_filter("PNG or JPEG", &["png", "jpg", "jpeg"])
                    .pick_file()
                {
                    let _ = start(ui.ctx(), root, name, endpoint, None, move || local(&path));
                }
            }
        } else {
            ui.colored_label(
                MUTED,
                "A recognized remote address is required to choose an owner image.",
            );
        }
        if ui
            .add_enabled(!busy && saved, Button::new("Clear owner image"))
            .clicked()
        {
            if let Ok(mut state) = cache(ui.ctx()).lock() {
                state.clear = Some((root.clone(), name.into()));
            }
            ui.ctx().request_repaint();
            ui.close();
        }
    };
    // A compact window shows the whole rail in a popup. A second root
    // popup would dismiss the rail and its trigger on the following frame.
    use eframe::egui::containers::menu::{MenuState, SubMenu, is_in_menu};
    if is_in_menu(ui) {
        if open {
            MenuState::from_ui(ui, |state, _| {
                state.open_item = Some(SubMenu::id_from_widget_id(more.id))
            });
        }
        SubMenu::new().show(ui, &more, contents);
    } else {
        let menu = more.id.with((root, endpoint));
        if open {
            Popup::open_id(ui.ctx(), menu);
        }
        Popup::menu(&more).id(menu).show(contents);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn sample(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
        let image = image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            w,
            h,
            image::Rgb([120, 60, 30]),
        ));
        let mut file = Cursor::new(Vec::new());
        image.write_to(&mut file, format).unwrap();
        file.into_inner()
    }

    fn finish(ctx: &Context, images: &mut Images) -> Option<String> {
        let start = Instant::now();
        loop {
            let error = update(ctx, images);
            if cache(ctx).lock().unwrap().pending.is_none() {
                return error;
            }
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn rejects_invalid_oversized_and_invisible_images() {
        assert!(thumbnail(b"broken").is_err());
        assert!(thumbnail(&vec![0; MAX_INPUT + 1]).is_err());
        assert!(thumbnail(&sample(2049, 8, ImageFormat::Png)).is_err());
        let mut transparent = Cursor::new(Vec::new());
        image::DynamicImage::new_rgba8(32, 32)
            .write_to(&mut transparent, ImageFormat::Png)
            .unwrap();
        assert!(thumbnail(transparent.get_ref()).is_err());
        let jpg = thumbnail(&sample(85, 41, ImageFormat::Jpeg)).unwrap();
        assert_eq!(jpg.len(), SIDE * SIDE * 4);
        assert_eq!(jpg[3], 0);
        assert_eq!(jpg[(SIDE * SIDE / 2 + SIDE / 2) * 4 + 3], 255);
    }

    #[test]
    fn local_thumbnail_survives_source_removal_and_clears_without_reading_again() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let endpoint = "https://git.example/team/repo.git";
        let path = root.join("company.png");
        fs::write(&path, sample(32, 64, ImageFormat::Png)).unwrap();
        let ctx = Context::default();
        let mut images = Images::new();
        let input = path.clone();
        start(&ctx, root, "origin", endpoint, None, move || local(&input)).unwrap();
        assert!(finish(&ctx, &mut images).is_none());
        fs::remove_file(path).unwrap();
        let profile = serde_json::to_string(&images).unwrap();
        assert!(!profile.contains("company.png"));
        let mut images: Images = serde_json::from_str(&profile).unwrap();
        let ctx = Context::default();
        assert!(update(&ctx, &mut images).is_none());
        let id = lookup(&ctx, root, "origin", endpoint).unwrap();
        assert_eq!(
            description(&ctx, id).as_deref(),
            Some("Owner image chosen locally")
        );
        assert!(lookup(&ctx, root, "origin", "https://git.example/other/repo.git").is_none());
        assert!(lookup(&ctx, root, "mirror", endpoint).is_none());
        assert!(lookup(&ctx, &root.join("other"), "origin", endpoint).is_none());
        cache(&ctx).lock().unwrap().clear = Some((root.to_owned(), "origin".into()));
        assert!(update(&ctx, &mut images).is_none());
        assert!(lookup(&ctx, root, "origin", endpoint).is_none());
        assert!(images.is_empty());
    }

    #[test]
    fn ambiguous_remote_does_not_inherit_the_wrong_picture() {
        let name = "origin/team/main";
        assert_eq!(unique_remote(name, |r| r == "origin"), Some("origin"));
        assert_eq!(
            unique_remote(name, |r| r == "origin/team"),
            Some("origin/team")
        );
        assert_eq!(unique_remote(name, |_| true), None);
        assert_eq!(unique_remote(name, |_| false), None);
    }

    #[test]
    fn provider_name_only_follows_a_successful_thumbnail() {
        let ctx = Context::default();
        let root = Path::new("repo");
        let endpoint = "https://git.example/team/app.git";
        let mut images = Images::new();
        import(
            &ctx,
            root,
            "origin",
            endpoint,
            "Team",
            sample(16, 16, ImageFormat::Png),
        )
        .unwrap();
        assert!(finish(&ctx, &mut images).is_none());
        let id = lookup(&ctx, root, "origin", endpoint).unwrap();
        assert_eq!(description(&ctx, id).as_deref(), Some("Owned by Team"));
        import(&ctx, root, "origin", endpoint, "Team", vec![0; 16]).unwrap();
        assert!(finish(&ctx, &mut images).is_some());
        assert_eq!(lookup(&ctx, root, "origin", endpoint), Some(id));
        import(&ctx, root, "origin", endpoint, "Someone else", vec![0; 16]).unwrap();
        assert!(finish(&ctx, &mut images).is_some());
        assert_eq!(lookup(&ctx, root, "origin", endpoint), None);
        assert_eq!(description(&ctx, id), None);
        assert!(images.is_empty());
    }
}
