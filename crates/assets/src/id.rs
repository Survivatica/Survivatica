//! Resource identifiers (`namespace:path`) and their file locations.

/// Split `ns:path` (namespace defaults to `minecraft`).
pub fn split(id: &str) -> (&str, &str) {
    id.split_once(':').unwrap_or(("minecraft", id))
}

/// Canonical `ns:path` form.
pub fn normalize(id: &str) -> String {
    let (ns, path) = split(id);
    format!("{ns}:{path}")
}

/// Location below `assets/` of a resource of `kind` (e.g. `models`), with extension.
pub fn asset_path(kind: &str, id: &str, ext: &str) -> String {
    let (ns, path) = split(id);
    format!("{ns}/{kind}/{path}.{ext}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(normalize("block/stone"), "minecraft:block/stone");
        assert_eq!(asset_path("models", "mymod:block/x", "json"), "mymod/models/block/x.json");
        assert_eq!(asset_path("textures", "block/stone", "png"), "minecraft/textures/block/stone.png");
    }
}
