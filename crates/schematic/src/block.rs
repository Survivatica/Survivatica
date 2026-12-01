use std::fmt;
use std::sync::Arc;

use litestudio_nbt::{Compound, CompoundExt, Tag};

/// An immutable block state: namespaced id plus properties sorted by name.
/// Cheap to clone (reference counted).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockState(Arc<Inner>);

#[derive(PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Inner {
    id: Box<str>,
    props: Box<[(Box<str>, Box<str>)]>,
}

impl BlockState {
    pub fn new<K: Into<Box<str>>, V: Into<Box<str>>>(id: &str, props: impl IntoIterator<Item = (K, V)>) -> Self {
        let id = if id.contains(':') { id.into() } else { format!("minecraft:{id}").into() };
        let mut props: Vec<(Box<str>, Box<str>)> = props.into_iter().map(|(k, v)| (k.into(), v.into())).collect();
        props.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        props.dedup_by(|a, b| a.0 == b.0);
        Self(Arc::new(Inner { id, props: props.into() }))
    }

    pub fn simple(id: &str) -> Self {
        Self::new::<&str, &str>(id, [])
    }

    pub fn air() -> Self {
        Self::simple("minecraft:air")
    }

    /// Full id, e.g. `minecraft:oak_slab`.
    pub fn id(&self) -> &str {
        &self.0.id
    }

    /// Id without the namespace, e.g. `oak_slab`.
    pub fn name(&self) -> &str {
        self.0.id.split_once(':').map_or(&self.0.id, |(_, n)| n)
    }

    /// Namespace, e.g. `minecraft`.
    pub fn namespace(&self) -> &str {
        self.0.id.split_once(':').map_or("minecraft", |(ns, _)| ns)
    }

    pub fn is_vanilla(&self) -> bool {
        self.0.id.starts_with("minecraft:")
    }

    /// Air, cave air or void air (all three are empty space in the game).
    pub fn is_air(&self) -> bool {
        matches!(&*self.0.id, "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
    }

    pub fn prop(&self, key: &str) -> Option<&str> {
        self.0.props.binary_search_by(|(k, _)| (**k).cmp(key)).ok().map(|i| &*self.0.props[i].1)
    }

    pub fn properties(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.props.iter().map(|(k, v)| (&**k, &**v))
    }

    pub fn from_nbt(c: &Compound) -> crate::Result<Self> {
        let id = c.string("Name")?;
        let props = match c.get("Properties") {
            Some(Tag::Compound(p)) => p
                .iter()
                .map(|(k, v)| {
                    Ok((k.as_str(), v.as_str().ok_or_else(|| crate::Error::Format("non-string property".into()))?))
                })
                .collect::<crate::Result<Vec<_>>>()?,
            _ => Vec::new(),
        };
        Ok(Self::new(id, props))
    }

    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        c.insert("Name".into(), Tag::String(self.id().into()));
        if !self.0.props.is_empty() {
            let props = self.properties().map(|(k, v)| (k.to_owned(), Tag::String(v.to_owned()))).collect();
            c.insert("Properties".into(), Tag::Compound(props));
        }
        c
    }
}

/// `minecraft:oak_slab[type=double,waterlogged=false]`
impl fmt::Display for BlockState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())?;
        if !self.0.props.is_empty() {
            f.write_str("[")?;
            for (i, (k, v)) in self.properties().enumerate() {
                if i > 0 {
                    f.write_str(",")?;
                }
                write!(f, "{k}={v}")?;
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}

impl fmt::Debug for BlockState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_ignores_property_order() {
        let a = BlockState::new("oak_slab", [("waterlogged", "false"), ("type", "top")]);
        let b = BlockState::new("minecraft:oak_slab", [("type", "top"), ("waterlogged", "false")]);
        assert_eq!(a, b);
        assert_eq!(a.to_string(), "minecraft:oak_slab[type=top,waterlogged=false]");
        assert_eq!(a.prop("type"), Some("top"));
        assert_eq!(a.name(), "oak_slab");
        assert_eq!(BlockState::from_nbt(&a.to_nbt()).unwrap(), a);
    }
}
