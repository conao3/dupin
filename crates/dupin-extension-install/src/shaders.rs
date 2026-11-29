//! The `shaders` key of a package's `dupin` object: the backdrop shaders it contributes, read
//! the same way by the installer, `dupin ext search` and the launcher.

use serde_json::{Map, Value};

use crate::Error;

const PACKAGE_JSON: &str = "package.json";
/// Shaders one package may contribute.
const MAX_SHADERS: usize = 16;
/// The longest shader file, as the launcher's backdrop compiles it.
pub(crate) const MAX_SHADER_BYTES: u64 = 32 * 1024;
const HINT: &str = "`shaders` takes `{ \"<name>\": { \"title\": \"<title>\", \"file\": \"<file>.wgsl\" } }`; see docs/features/shaders.md.";
/// The keys only a package that runs JavaScript reads, which a shader pack can't hold.
const CODE_KEYS: [&str; 7] = [
    "main",
    "defaultSearch",
    "emptyQuery",
    "match",
    "preferences",
    "capabilities",
    "provides",
];

/// One backdrop shader a package contributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shader {
    /// What `backdrop = "ext:<package>/<name>"` picks it by.
    pub name: String,
    /// What Settings lists it as.
    pub title: String,
    /// The WGSL file, relative to the package folder, without a leading `./`.
    pub file: String,
}

fn problem(field: &str, message: impl Into<String>) -> Error {
    Error::new("invalid-manifest", message)
        .file(PACKAGE_JSON)
        .field(format!("dupin.shaders{field}"))
        .hint(HINT)
}

/// The shaders `dupin` declares, in the order of their names; none without a `shaders` key.
/// A package without a `keyword` is a shader pack: it must declare a shader and runs no code,
/// so it may not hold a key that only code reads.
pub fn parse(dupin: &Map<String, Value>) -> Result<Vec<Shader>, Error> {
    let shaders = match dupin.get("shaders") {
        None => Vec::new(),
        Some(Value::Object(shaders)) => {
            if shaders.len() > MAX_SHADERS {
                return Err(problem("", format!("declares more than {MAX_SHADERS} shaders")));
            }
            shaders
                .iter()
                .map(|(name, shader)| parse_one(name, shader))
                .collect::<Result<_, _>>()?
        }
        Some(_) => return Err(problem("", "must be an object")),
    };
    if dupin.contains_key("keyword") || shaders.is_empty() {
        return Ok(shaders);
    }
    if let Some(key) = CODE_KEYS.iter().find(|key| dupin.contains_key(**key)) {
        return Err(Error::new(
            "invalid-manifest",
            "is read only by a package that runs code, and a package without a `keyword` runs none",
        )
        .file(PACKAGE_JSON)
        .field(format!("dupin.{key}"))
        .hint("Give the package a `keyword` to run its code, or leave the key out of a package that only contributes shaders."));
    }
    Ok(shaders)
}

fn parse_one(name: &str, shader: &Value) -> Result<Shader, Error> {
    let field = format!(".{name}");
    let named = (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !named {
        return Err(problem(
            &field,
            "must be named by 1–64 lowercase letters, digits or hyphens",
        ));
    }
    let Value::Object(shader) = shader else {
        return Err(problem(&field, "must be an object"));
    };
    if let Some(key) = shader
        .keys()
        .find(|key| !["title", "file"].contains(&key.as_str()))
    {
        return Err(problem(&format!("{field}.{key}"), "is not a key Dupin reads"));
    }
    let title = match shader.get("title") {
        Some(Value::String(title))
            if !title.trim().is_empty()
                && title.chars().count() <= 80
                && !title.chars().any(char::is_control) =>
        {
            title.clone()
        }
        Some(_) => {
            return Err(problem(
                &format!("{field}.title"),
                "must be 1–80 printable characters",
            ));
        }
        None => return Err(problem(&format!("{field}.title"), "is missing")),
    };
    let file = match shader.get("file") {
        Some(Value::String(file)) => file.strip_prefix("./").unwrap_or(file),
        Some(_) => return Err(problem(&format!("{field}.file"), "must be a string")),
        None => return Err(problem(&format!("{field}.file"), "is missing")),
    };
    if !file.ends_with(".wgsl") || crate::tree::check_path(file).is_err() {
        return Err(problem(
            &format!("{field}.file"),
            "must be a relative path to a .wgsl file inside the package",
        ));
    }
    Ok(Shader {
        name: name.to_owned(),
        title,
        file: file.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parsed(dupin: Value) -> Result<Vec<Shader>, Error> {
        let Value::Object(dupin) = dupin else {
            unreachable!()
        };
        parse(&dupin)
    }

    #[test]
    fn a_shader_pack_declares_shaders_and_no_keyword() {
        let shaders = parsed(json!({
            "title": "Neon",
            "shaders": {
                "grid": { "title": "Neon Grid", "file": "./shaders/grid.wgsl" },
                "glow": { "title": "Glow", "file": "glow.wgsl" }
            }
        }))
        .unwrap();
        assert_eq!(
            shaders,
            vec![
                Shader {
                    name: "glow".into(),
                    title: "Glow".into(),
                    file: "glow.wgsl".into()
                },
                Shader {
                    name: "grid".into(),
                    title: "Neon Grid".into(),
                    file: "shaders/grid.wgsl".into()
                },
            ]
        );
    }

    #[test]
    fn a_package_with_a_keyword_may_also_contribute_shaders() {
        let shaders = parsed(json!({
            "title": "Neon",
            "keyword": "neon",
            "main": "main.js",
            "shaders": { "grid": { "title": "Grid", "file": "grid.wgsl" } }
        }))
        .unwrap();
        assert_eq!(shaders.len(), 1);
        assert_eq!(parsed(json!({"title": "W", "keyword": "wc"})).unwrap(), vec![]);
    }

    #[test]
    fn a_shader_pack_holds_no_key_only_code_reads() {
        let error = parsed(json!({
            "title": "Neon",
            "main": "main.js",
            "shaders": { "grid": { "title": "Grid", "file": "grid.wgsl" } }
        }))
        .unwrap_err();
        assert_eq!(error.field.as_deref(), Some("dupin.main"));
    }

    #[test]
    fn problems_name_the_field_at_fault() {
        let one = |shader: Value| json!({"title": "N", "shaders": { "grid": shader }});
        for (dupin, field) in [
            (json!({"title": "N", "shaders": []}), "dupin.shaders"),
            (
                json!({"title": "N", "shaders": { "Grid": { "title": "G", "file": "g.wgsl" } }}),
                "dupin.shaders.Grid",
            ),
            (one(json!({"file": "g.wgsl"})), "dupin.shaders.grid.title"),
            (one(json!({"title": "G"})), "dupin.shaders.grid.file"),
            (
                one(json!({"title": "G", "file": "g.glsl"})),
                "dupin.shaders.grid.file",
            ),
            (
                one(json!({"title": "G", "file": "../g.wgsl"})),
                "dupin.shaders.grid.file",
            ),
            (
                one(json!({"title": "G", "file": "/g.wgsl"})),
                "dupin.shaders.grid.file",
            ),
            (
                one(json!({"title": "G", "file": "g.wgsl", "entry": "x"})),
                "dupin.shaders.grid.entry",
            ),
        ] {
            assert_eq!(parsed(dupin).unwrap_err().field.as_deref(), Some(field));
        }
        let many: Map<String, Value> = (0..=MAX_SHADERS)
            .map(|i| (format!("s{i}"), json!({"title": "S", "file": "s.wgsl"})))
            .collect();
        assert_eq!(
            parsed(json!({"title": "N", "shaders": many}))
                .unwrap_err()
                .field
                .as_deref(),
            Some("dupin.shaders")
        );
    }
}
