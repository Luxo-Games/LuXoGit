//! Build-time renderer for the standalone SVG sprite. The offline prototype
//! carries an inline copy, checked against the compiled atlas in tests.
use resvg::{tiny_skia, usvg, usvg::roxmltree};
use std::collections::BTreeMap;

// The desktop requests icons by name, including dynamically selected ones.
// Keep the tile order independent of the order of the XML elements.
const REQUIRED: &[&str] = &[
    "lx-portrait-0",
    "lx-portrait-1",
    "lx-portrait-2",
    "lx-portrait-3",
    "lx-portrait-4",
    "ic-Fetch",
    "ic-Pull",
    "ic-Push",
    "ic-Stash",
    "ic-Pop",
    "ic-Find",
    "ic-Layout",
    "ic-More",
    "ic-Branch",
    "ic-History",
    "ic-Changes",
    "ic-Tools",
    "ic-Close",
    "ic-Copy",
    "ic-Tree",
    "ic-List",
    "ic-Expand",
    "ic-Folder",
    "ic-Filter",
    "ic-Local",
    "ic-Owner",
    "ic-Repository",
    "ic-Remote",
    "ic-Chevron",
    "ic-Down",
    "ic-Plus",
    "ic-File",
];

pub fn render(sprite: &str, source: &str) -> Result<(Vec<String>, Vec<u8>), String> {
    let doc = roxmltree::Document::parse(sprite)
        .map_err(|e| format!("{source}:{}: invalid icon sprite: {e}", e.pos()))?;
    let at = |node: roxmltree::Node| doc.text_pos_at(node.range().start);
    let mut symbols = BTreeMap::new();
    for symbol in doc.descendants().filter(|n| n.has_tag_name("symbol")) {
        let id = symbol
            .attribute("id")
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("{source}:{}: symbol without an id", at(symbol)))?;
        if let Some(first) = symbols.insert(id, symbol) {
            return Err(format!(
                "{source}:{}: duplicate {id}, first defined at {}",
                at(symbol),
                at(first)
            ));
        }
    }

    let mut names = Vec::new();
    let mut pixels = Vec::new();
    for &id in REQUIRED {
        let symbol = symbols.get(id).copied().ok_or_else(|| {
            format!(
                "{source}:{}: missing required symbol {id}",
                at(doc.root_element())
            )
        })?;
        let location = format!("{source}:{}: {id}", at(symbol));
        let bounds = symbol.attribute("viewBox").unwrap_or_default();
        let coords = svgtypes::NumberListParser::from(bounds)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{location}: invalid viewBox: {e}"))?;
        if !matches!(coords.as_slice(), [_, _, w, h] if *w > 0. && *h > 0.)
            || !coords.iter().all(|v| v.is_finite())
        {
            return Err(format!("{location}: expected a valid viewBox"));
        }
        // usvg skips malformed paths, which can silently remove part of a symbol.
        for path in symbol.descendants().filter(|n| n.has_tag_name("path")) {
            let data = path.attribute("d").unwrap_or_default();
            if data.trim().is_empty() || svgtypes::PathParser::from(data).any(|p| p.is_err()) {
                return Err(format!("{source}:{}: {id}: invalid path data", at(path)));
            }
        }
        let paths: String = symbol.children().map(|n| &sprite[n.range()]).collect();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="{bounds}">{paths}</svg>"#
        ).replace("currentColor", "#ffffff");
        let tree = usvg::Tree::from_str(&svg, &Default::default())
            .map_err(|e| format!("{location}: {e}"))?;
        let mut tile = tiny_skia::Pixmap::new(64, 64).unwrap();
        resvg::render(&tree, tiny_skia::Transform::identity(), &mut tile.as_mut());
        if tile.pixels().iter().all(|p| p.alpha() == 0) {
            return Err(format!("{location}: empty icon"));
        }
        names.push(id.strip_prefix("ic-").unwrap_or(id).to_owned());
        pixels.extend(rgba(&tile));
    }
    Ok((names, pixels))
}

pub fn rgba(image: &tiny_skia::Pixmap) -> Vec<u8> {
    image
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}
