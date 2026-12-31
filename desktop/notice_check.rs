use sha2::{Digest, Sha256};

// tools/third_party.py checks the original .crate archives. Ordinary (including
// offline and cross-target) builds need only the reviewed inputs in the tree.
pub fn verify(inputs: &[String; 5], expected: &str) -> Result<(), &'static str> {
    let catalog = &inputs[4];
    for font in [
        "Ubuntu-Light.ttf (fonts/UFL.txt)",
        "NotoEmoji-Regular.ttf (fonts/OFL.txt)",
        "Hack-Regular.ttf (fonts/Hack-Regular.txt)",
        "emoji-icon-font.ttf (fonts/emoji-icon-font-mit-license.txt)",
    ] {
        if !catalog.contains(font) {
            return Err("Missing default font notice");
        }
    }
    let digest = Sha256::digest(inputs.join("\0"));
    if format!("{digest:x}") != expected.trim() {
        return Err("The third-party notices or their dependency inputs changed");
    }
    Ok(())
}
