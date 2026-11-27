//! Blockstate definitions (`assets/<ns>/blockstates/<block>.json`): which
//! models, with which rotations, a given block state uses.

use litestudio_schematic::BlockState;
use serde_json::Value;

/// A model reference from a blockstate file.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelRef {
    /// Model id, e.g. `minecraft:block/oak_stairs`.
    pub model: String,
    /// Rotation around X then Y, in degrees (multiples of 90).
    pub x: i32,
    pub y: i32,
    pub uvlock: bool,
}

/// `prop=value` conditions; a condition value may list alternatives (`a|b`).
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Props(Vec<(String, Vec<String>)>),
    Or(Vec<Condition>),
    And(Vec<Condition>),
}

impl Condition {
    fn matches(&self, state: &BlockState) -> bool {
        match self {
            Condition::Props(props) => {
                props.iter().all(|(k, values)| state.prop(k).is_some_and(|v| values.iter().any(|a| a == v)))
            }
            Condition::Or(cs) => cs.iter().any(|c| c.matches(state)),
            Condition::And(cs) => cs.iter().all(|c| c.matches(state)),
        }
    }

    fn parse(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        if let Some(list) = obj.get("OR").and_then(Value::as_array) {
            return Some(Condition::Or(list.iter().filter_map(Condition::parse).collect()));
        }
        if let Some(list) = obj.get("AND").and_then(Value::as_array) {
            return Some(Condition::And(list.iter().filter_map(Condition::parse).collect()));
        }
        let props = obj
            .iter()
            .map(|(k, v)| {
                let text = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                (k.clone(), text.split('|').map(str::to_owned).collect())
            })
            .collect();
        Some(Condition::Props(props))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BlockStateDef {
    /// (`prop=value` pairs of the variant key, model)
    Variants(Vec<(Vec<(String, String)>, ModelRef)>),
    /// (condition, model); no condition = always applies
    Multipart(Vec<(Option<Condition>, ModelRef)>),
}

/// A variant value is one model or a weighted list (we take the first).
fn parse_model_ref(v: &Value) -> Option<ModelRef> {
    let v = match v {
        Value::Array(list) => list.first()?,
        other => other,
    };
    let obj = v.as_object()?;
    Some(ModelRef {
        model: crate::id::normalize(obj.get("model")?.as_str()?),
        x: obj.get("x").and_then(Value::as_i64).unwrap_or(0) as i32,
        y: obj.get("y").and_then(Value::as_i64).unwrap_or(0) as i32,
        uvlock: obj.get("uvlock").and_then(Value::as_bool).unwrap_or(false),
    })
}

impl BlockStateDef {
    pub fn parse(v: &Value) -> Option<Self> {
        if let Some(variants) = v.get("variants").and_then(Value::as_object) {
            let list = variants
                .iter()
                .filter_map(|(key, value)| {
                    let conds = key
                        .split(',')
                        .filter(|s| !s.is_empty())
                        .filter_map(|kv| kv.split_once('='))
                        .map(|(k, v)| (k.to_owned(), v.to_owned()))
                        .collect();
                    Some((conds, parse_model_ref(value)?))
                })
                .collect();
            return Some(Self::Variants(list));
        }
        if let Some(parts) = v.get("multipart").and_then(Value::as_array) {
            let list = parts
                .iter()
                .filter_map(|part| {
                    let when = part.get("when").and_then(Condition::parse);
                    Some((when, parse_model_ref(part.get("apply")?)?))
                })
                .collect();
            return Some(Self::Multipart(list));
        }
        None
    }

    /// First model referenced anywhere in the definition.
    pub fn first_model(&self) -> Option<&ModelRef> {
        match self {
            BlockStateDef::Variants(list) => list.first().map(|(_, m)| m),
            BlockStateDef::Multipart(parts) => parts.first().map(|(_, m)| m),
        }
    }

    /// Models to draw for `state`.
    ///
    /// Variants: the most specific variant whose conditions all hold; when none
    /// does (e.g. a state missing some properties), the one satisfying the most
    /// conditions.
    pub fn resolve(&self, state: &BlockState) -> Vec<ModelRef> {
        match self {
            BlockStateDef::Variants(list) => {
                let score = |conds: &[(String, String)]| conds.iter().filter(|(k, v)| state.prop(k) == Some(v)).count();
                let full = list.iter().filter(|(c, _)| score(c) == c.len()).max_by_key(|(c, _)| c.len());
                if let Some((_, m)) = full {
                    return vec![m.clone()];
                }
                list.iter().max_by_key(|(c, _)| score(c)).map(|(_, m)| vec![m.clone()]).unwrap_or_default()
            }
            BlockStateDef::Multipart(parts) => parts
                .iter()
                .filter(|(when, _)| when.as_ref().is_none_or(|c| c.matches(state)))
                .map(|(_, m)| m.clone())
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn st(props: &[(&str, &str)]) -> BlockState {
        BlockState::new("minecraft:test", props.iter().copied())
    }

    #[test]
    fn variants_match_partial_keys_and_weighted_lists() {
        let def = BlockStateDef::parse(&json!({"variants": {
            "facing=east,half=bottom": {"model": "block/a", "y": 90, "uvlock": true},
            "facing=west,half=bottom": [{"model": "block/b"}, {"model": "block/c"}],
            "": {"model": "block/default"}
        }}))
        .unwrap();
        let r = def.resolve(&st(&[("facing", "east"), ("half", "bottom"), ("waterlogged", "false")]));
        assert_eq!(r, vec![ModelRef { model: "minecraft:block/a".into(), x: 0, y: 90, uvlock: true }]);
        assert_eq!(def.resolve(&st(&[("facing", "west"), ("half", "bottom")]))[0].model, "minecraft:block/b");
        // "" matches everything
        assert_eq!(def.resolve(&st(&[("facing", "up")]))[0].model, "minecraft:block/default");
    }

    #[test]
    fn multipart_or_and_alternatives() {
        let def = BlockStateDef::parse(&json!({"multipart": [
            {"apply": {"model": "block/post"}},
            {"when": {"north": "true"}, "apply": {"model": "block/side"}},
            {"when": {"OR": [{"east": "low"}, {"east": "tall"}]}, "apply": {"model": "block/east", "y": 90}},
            {"when": {"AND": [{"up": "true"}, {"west": "none|low"}]}, "apply": {"model": "block/up"}}
        ]}))
        .unwrap();
        let models = |p: &[(&str, &str)]| def.resolve(&st(p)).into_iter().map(|m| m.model).collect::<Vec<_>>();
        assert_eq!(models(&[]), vec!["minecraft:block/post"]);
        assert_eq!(
            models(&[("north", "true"), ("east", "tall")]),
            vec!["minecraft:block/post", "minecraft:block/side", "minecraft:block/east"]
        );
        assert_eq!(models(&[("up", "true"), ("west", "low")]), vec!["minecraft:block/post", "minecraft:block/up"]);
        assert_eq!(models(&[("up", "true"), ("west", "tall")]), vec!["minecraft:block/post"]);
    }

    #[test]
    fn missing_properties_pick_the_closest_variant() {
        let def = BlockStateDef::parse(&json!({"variants": {
            "axis=x": {"model": "block/x"},
            "axis=y": {"model": "block/y"}
        }}))
        .unwrap();
        assert_eq!(def.resolve(&st(&[])).len(), 1);
    }
}
