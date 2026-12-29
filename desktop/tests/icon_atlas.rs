#[path = "../icon_atlas.rs"]
mod icon_atlas;

const SPRITE: &str = include_str!("../icons.svg");
const HTML: &str = include_str!("../../LuXoGit Design/Prototype/LuXoGit.html");
const NAMES: &[&str] = include!(concat!(env!("OUT_DIR"), "/icon_names.rs"));
const TILES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/art.rgba"));

#[test]
fn offline_prototype_matches_the_compiled_icons() {
    let (_, block) = HTML.split_once("<!-- Begin shared icons.").unwrap();
    let (_, block) = block.split_once("-->").unwrap();
    let (svg, _) = block.split_once("<!-- End shared icons -->").unwrap();
    let (names, tiles) = icon_atlas::render(svg, "LuXoGit.html").unwrap();
    assert_eq!(names, NAMES);
    const SIZE: usize = 64 * 64 * 4;
    assert_eq!(TILES.len(), NAMES.len() * SIZE);
    assert_eq!(tiles.len(), TILES.len());
    for ((name, desktop), prototype) in NAMES
        .iter()
        .zip(TILES.as_chunks::<SIZE>().0)
        .zip(tiles.as_chunks::<SIZE>().0)
    {
        assert!(
            desktop == prototype,
            "Resync {name} with tools/sync-icons.py"
        );
    }
    for name in ["Local", "Owner", "Repository"] {
        assert!(NAMES.contains(&name));
        assert!(HTML.contains(&format!("#ic-{name}")));
    }
}

fn replace_symbol(id: &str, replacement: &str) -> String {
    let doc = resvg::usvg::roxmltree::Document::parse(SPRITE).unwrap();
    let node = doc
        .descendants()
        .find(|n| n.attribute("id") == Some(id))
        .unwrap();
    let mut result = SPRITE.to_owned();
    result.replace_range(node.range(), replacement);
    result
}

#[test]
fn symbol_attribute_order_quotes_and_spacing_do_not_affect_tiles() {
    let doc = resvg::usvg::roxmltree::Document::parse(SPRITE).unwrap();
    let local = doc
        .descendants()
        .find(|n| n.attribute("id") == Some("ic-Local"))
        .unwrap();
    let content: String = local.children().map(|n| &SPRITE[n.range()]).collect();
    let bounds = local.attribute("viewBox").unwrap();
    let reformatted = replace_symbol(
        "ic-Local",
        &format!("<symbol\n  viewBox='{bounds}'\n  id = 'ic-Local'>{content}</symbol>"),
    );
    let (names, tiles) = icon_atlas::render(&reformatted, "fixture.svg").unwrap();
    assert_eq!(names, NAMES);
    assert!(tiles == TILES);
}

#[test]
fn broken_icons_report_the_source_location_and_id() {
    for (id, replacement, name, reason) in [
        ("ic-Local", "", "ic-Local", "missing"),
        (
            "ic-Owner",
            "<symbol id='ic-Local'/>",
            "ic-Local",
            "duplicate",
        ),
        (
            "ic-Repository",
            "<symbol id='ic-Repository' viewBox='0 0 0 20'/>",
            "ic-Repository",
            "viewBox",
        ),
        (
            "ic-Owner",
            "<symbol id='ic-Owner' viewBox='0 0 20 20'><circle r='5'/><path d='bad'/></symbol>",
            "ic-Owner",
            "path",
        ),
        (
            "ic-Plus",
            "<symbol id='ic-Plus' viewBox='0 0 20 20'/>",
            "ic-Plus",
            "empty",
        ),
    ] {
        let bad = replace_symbol(id, replacement);
        let error = icon_atlas::render(&bad, "fixture.svg").unwrap_err();
        assert!(
            error.starts_with("fixture.svg:") && error.contains(name) && error.contains(reason),
            "{error}"
        );
    }
}
