use std::sync::Arc;

pub const FLOW: &str = include_str!("shaders/flow.wgsl");
const PRELUDE: &str = include_str!("shaders/prelude.wgsl");
const ENTRY: &str = include_str!("shaders/entry.wgsl");

pub const EXAMPLES: [(&str, &str, &str); 4] = [
    (
        "aurora",
        "Aurora",
        include_str!("../../../examples/shaders/aurora.wgsl"),
    ),
    (
        "embers",
        "Embers",
        include_str!("../../../examples/shaders/embers.wgsl"),
    ),
    (
        "snow",
        "Snow",
        include_str!("../../../examples/shaders/snow.wgsl"),
    ),
    (
        "matrix",
        "Matrix",
        include_str!("../../../examples/shaders/matrix.wgsl"),
    ),
];

pub const MAX_LEN: usize = 32 * 1024;

pub fn builtin() -> Arc<str> {
    wrap(FLOW).0.into()
}

fn wrap(user: &str) -> (String, u32) {
    let head = format!("{}\n{PRELUDE}\n", rune::render::CLIP_WGSL);
    let first_user_line = head.lines().count() as u32 + 1;
    (format!("{head}{user}\n{ENTRY}"), first_user_line)
}

#[cfg(not(target_arch = "wasm32"))]
const NAGA_STACK: usize = 1 << 30;

#[cfg(not(target_arch = "wasm32"))]
pub fn on_naga_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("backdrop shader".into())
            .stack_size(NAGA_STACK)
            .spawn_scoped(scope, f)
            .expect("a thread for the backdrop shader");
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

#[cfg(target_arch = "wasm32")]
pub fn on_naga_stack<T>(f: impl FnOnce() -> T) -> T {
    f()
}

pub type PlatformCheck = fn(&naga::Module, &naga::valid::ModuleInfo) -> Result<(), String>;

pub fn compile(user: &str, platform: PlatformCheck) -> Result<Arc<str>, String> {
    if user.len() > MAX_LEN {
        return Err(format!(
            " is {} KB; a backdrop shader can be at most {} KB",
            user.len().div_ceil(1024),
            MAX_LEN / 1024
        ));
    }
    on_naga_stack(|| check(user, platform))
}

fn check(user: &str, platform: PlatformCheck) -> Result<Arc<str>, String> {
    let (full, first_user_line) = wrap(user);
    let at = |loc: Option<naga::SourceLocation>| match loc {
        Some(loc) if loc.line_number >= first_user_line => {
            format!(
                "{}:{}: ",
                loc.line_number - first_user_line + 1,
                loc.line_position
            )
        }
        _ => " ".to_owned(),
    };
    let module = naga::front::wgsl::parse_str(&full)
        .map_err(|e| format!("{}{}", at(e.location(&full)), e.message()))?;
    let rune_clip_half_floats = naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32;
    let caps = naga::valid::Capabilities::default() | rune_clip_half_floats;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), caps)
        .validate(&module)
        .map_err(|e| format!("{}{}", at(e.location(&full)), chain(e.as_inner())))?;
    let span_at = |span: naga::Span| at(span.is_defined().then(|| span.location(&full)));
    if let Some((h, o)) = module.overrides.iter().next() {
        let name = o.name.as_deref().unwrap_or("");
        return Err(format!(
            "{}`override {name}` isn't supported; use a `const`",
            span_at(module.overrides.get_span(h))
        ));
    }
    for (h, g) in module.global_variables.iter() {
        let name = g.name.as_deref().unwrap_or("");
        if g.binding.is_some() && name != "dupin_u" {
            return Err(format!(
                "{}`{name}` binds a resource Dupin doesn't provide; a backdrop reads only `b`",
                span_at(module.global_variables.get_span(h))
            ));
        }
    }
    platform(&module, &info)?;
    Ok(full.into())
}

fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        out.push_str(": ");
        out.push_str(&c.to_string());
        cause = c.source();
    }
    out
}

pub fn naga_only(_: &naga::Module, _: &naga::valid::ModuleInfo) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compile(user: &str) -> Result<Arc<str>, String> {
        super::compile(user, naga_only)
    }

    #[test]
    fn the_builtin_shader_compiles() {
        compile(FLOW).unwrap();
    }

    #[test]
    fn every_example_compiles_and_is_listed() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/shaders");
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "wgsl"))
            .map(|p| p.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        files.sort();
        let mut offered: Vec<String> = EXAMPLES.iter().map(|(n, _, _)| (*n).to_owned()).collect();
        offered.sort();
        assert_eq!(files, offered, "EXAMPLES and {} disagree", dir.display());
        for (name, _, src) in EXAMPLES {
            if let Err(e) = compile(src) {
                panic!("{name}.wgsl:{e}");
            }
        }
    }

    #[test]
    fn errors_point_into_the_users_file() {
        let e = compile("fn backdrop(p: vec2f, b: Backdrop) -> vec4f {\n    return nope;\n}\n").unwrap_err();
        assert!(e.starts_with("2:"), "{e}");
    }

    #[test]
    fn an_override_is_an_error() {
        let e = compile("override k: f32 = 1.0;\nfn backdrop(p: vec2f, b: Backdrop) -> vec4f {\n    return vec4f(k);\n}\n")
            .unwrap_err();
        assert!(e.starts_with("1:") && e.contains("override"), "{e}");
    }

    #[test]
    fn a_binding_dupin_doesnt_provide_is_an_error() {
        let e = compile(
            "@group(0) @binding(1) var<uniform> mine: vec4f;\nfn backdrop(p: vec2f, b: Backdrop) -> vec4f {\n    return mine;\n}\n",
        )
        .unwrap_err();
        assert!(e.starts_with("1:") && e.contains("`mine`"), "{e}");
    }

    #[test]
    fn a_file_past_the_limit_is_an_error() {
        let e = compile(&" ".repeat(MAX_LEN + 1)).unwrap_err();
        assert!(e.contains("at most"), "{e}");
    }

    #[test]
    fn a_missing_entry_function_is_an_error() {
        assert!(compile("fn other() {}").is_err());
    }

    #[test]
    fn the_platform_check_runs_last() {
        fn refuse(_: &naga::Module, _: &naga::valid::ModuleInfo) -> Result<(), String> {
            Err(" refused".into())
        }
        assert_eq!(super::compile(FLOW, refuse).unwrap_err(), " refused");
    }
}
