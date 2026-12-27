//! Android supplies logical family names, file indices and fallback order
//! separately from the family names embedded in the files themselves.
use super::{Fonts, Member, Source};
use std::{collections::HashMap, path::Path};

#[cfg(target_os = "android")]
pub(super) fn discover(fonts: &mut Fonts) {
    for (dir, configs) in [
        (
            "/system/fonts",
            &["/system/etc/font_fallback.xml", "/system/etc/fonts.xml"][..],
        ),
        (
            "/product/fonts",
            &["/product/etc/fonts_customization.xml"][..],
        ),
    ] {
        fonts.add_dir(dir);
        for path in configs {
            if let Ok(xml) = std::fs::read_to_string(path)
                && configure(fonts, Path::new(dir), &xml)
            {
                break;
            }
        }
    }
}

// Resolve only files discovered in the designated directory. XML is metadata,
// never a request to open arbitrary paths. Later OEM names replace system ones.
pub(super) fn configure(fonts: &mut Fonts, dir: &Path, xml: &str) -> bool {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return false;
    };
    let root = doc.root_element();
    let product = root.has_tag_name("fonts-modification");
    if !product && !root.has_tag_name("familyset") {
        return false;
    }
    let files: HashMap<_, _> = fonts
        .faces
        .iter()
        .filter_map(|face| {
            let Source::File(path) = &face.source else {
                return None;
            };
            Some(((path.strip_prefix(dir).ok()?, face.index), face.id))
        })
        .collect();
    let mut matched = false;
    let mut first = !product;
    for node in root.children().filter(|n| n.is_element()) {
        let name = node.attribute("name");
        if node.has_tag_name("alias") {
            if let (Some(name), Some(to)) = (name, node.attribute("to")) {
                let weight = node.attribute("weight").and_then(|v| v.parse().ok());
                fonts.aliases.insert(name.into(), (to.into(), weight));
            }
            continue;
        }
        if !node.has_tag_name("family") && !node.has_tag_name("family-list") {
            continue;
        }
        // A product named family overrides the name, not the system's
        // default fallback. There is no locale input for new-locale-family.
        if product
            && (name.is_none() || node.attribute("customizationType") != Some("new-named-family"))
        {
            continue;
        }
        let mut members = Vec::new();
        for family in node.descendants().filter(|n| n.has_tag_name("family")) {
            let order = fonts.order.len();
            for font in family.children().filter(|n| n.has_tag_name("font")) {
                let Some(file) = font.text() else { continue };
                let Ok(index) = font.attribute("index").unwrap_or("0").parse() else {
                    continue;
                };
                let Some(&id) = files.get(&(Path::new(file.trim()), index)) else {
                    continue;
                };
                matched = true;
                if first || name.is_none() {
                    fonts.order.entry(id).or_insert(order);
                }
                members.push(Member {
                    id,
                    weight: font
                        .attribute("weight")
                        .and_then(|w| w.parse().ok())
                        .unwrap_or(400),
                    italic: font.attribute("style") == Some("italic"),
                });
            }
        }
        if !members.is_empty() {
            first = false;
            if let Some(name) = name {
                fonts.named.insert(name.into(), members);
            }
        }
    }
    matched
}
