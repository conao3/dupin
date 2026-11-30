//! A backdrop shader's WGSL: the built-in shader or a user's file, wrapped in Dupin's prelude and
//! entry point and validated, so a broken file is a message instead of a crash. Nothing here
//! touches a platform, so the app and the website's demo compile the same module.

use std::sync::Arc;

pub const FLOW: &str = include_str!("shaders/flow.wgsl");
const PRELUDE: &str = include_str!("shaders/prelude.wgsl");
const ENTRY: &str = include_str!("shaders/entry.wgsl");

/// The shaders in `examples/shaders`: `(name, title, source)`.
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

/// The longest backdrop shader Dupin checks. Real ones are a few KB; the limit bounds how deeply
/// a file can nest, which naga's parser and writer recurse on.
pub const MAX_LEN: usize = 32 * 1024;

/// Flow, wrapped but not run through a platform check: the tests check it compiles, and the app
/// draws it from launch, where a Metal compile would add to the time before the panel can show.
pub fn builtin() -> Arc<str> {
    wrap(FLOW).0.into()
}

/// `user` between Dupin's prelude and entry point, and the line in the result that `user` starts on.
fn wrap(user: &str) -> (String, u32) {
    let head = format!("{}\n{PRELUDE}\n", rune::render::CLIP_WGSL);
    let first_user_line = head.lines().count() as u32 + 1;
    (format!("{head}{user}\n{ENTRY}"), first_user_line)
}

/// The stack for naga's work on a backdrop: deep enough for anything within `MAX_LEN`, which on
/// the main thread overflows naga's recursion and aborts. Only touched pages are committed.
#[cfg(not(target_arch = "wasm32"))]
const DEEP_STACK: usize = 1 << 30;

/// Run `f` on a thread with `DEEP_STACK`: anything that has naga parse, validate or translate a
/// user's shader, whether Dupin's check or Rune making the module and pipeline from it.
#[cfg(not(target_arch = "wasm32"))]
pub fn deep<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("backdrop shader".into())
            .stack_size(DEEP_STACK)
            .spawn_scoped(scope, f)
            .expect("a thread for the backdrop shader");
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// The browser has no threads to spare, and its WebGPU implementation parses the module itself,
/// so `f` runs in place. Nothing crosses a thread, so wgpu's web types, which aren't `Send`, can.
#[cfg(target_arch = "wasm32")]
pub fn deep<T>(f: impl FnOnce() -> T) -> T {
    f()
}

/// A check the platform adds after naga's, such as compiling the module the way its GPU backend
/// will.
pub type PlatformCheck = fn(&naga::Module, &naga::valid::ModuleInfo) -> Result<(), String>;

/// `user` (which defines `fn backdrop(p: vec2f, b: Backdrop) -> vec4f`) wrapped into a module
/// with Dupin's uniforms and entry points, validated by naga and then by `platform`. An error
/// reads `line:column: message`, counted in `user`, or starts with a space when nothing locates it.
pub fn compile(user: &str, platform: PlatformCheck) -> Result<Arc<str>, String> {
    if user.len() > MAX_LEN {
        return Err(format!(
            " is {} KB; a backdrop shader can be at most {} KB",
            user.len().div_ceil(1024),
            MAX_LEN / 1024
        ));
    }
    deep(|| check(user, platform))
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
    // Rune's clip helper unpacks half floats, which wgpu allows on Metal and WebGPU.
    let caps = naga::valid::Capabilities::default() | naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32;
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

/// An error and its causes, innermost last: naga's outer errors only name the function.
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

/// No check beyond naga's: where the GPU backend validates the module itself, as WebGPU does.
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
