use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::row::RowEffect;

use super::*;

mod items;

const DEADLINE: Duration = Duration::from_secs(2);

fn engine() -> Engine {
    Engine::new().unwrap()
}

fn timeout(timeout: Duration) -> Control {
    Control {
        deadline: (Instant::now() + timeout).into(),
        is_cancelled: Box::new(|| false),
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn load(root: &Path) -> Result<Package, Diagnostic> {
    let sources = Sources::read(root, DEFAULT_ENTRY)?;
    Package::compile(sources, timeout(DEADLINE)).map_err(|error| match error {
        RunError::Failed(diagnostic) => diagnostic,
        RunError::Cancelled => panic!("nothing cancels a test's compile"),
    })
}

fn package(files: &[(&str, &str)]) -> (tempfile::TempDir, Result<Package, Diagnostic>) {
    let folder = tempfile::tempdir().unwrap();
    for (name, source) in files {
        let path = folder.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let loaded = load(folder.path());
    (folder, loaded)
}

fn search(package: &Package, query: &str) -> Result<Vec<Row>, RunError> {
    package.search(query, MAX_ROWS, timeout(DEADLINE))
}

fn failure(result: Result<Vec<Row>, RunError>) -> Diagnostic {
    match result {
        Err(RunError::Failed(diagnostic)) => diagnostic,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn text(row: &Row) -> (&str, &str) {
    (&row.title, &row.subtitle)
}

fn run(source: &str, query: &str) -> Result<Vec<Row>, RunError> {
    let (_folder, loaded) = package(&[("main.js", source)]);
    search(&loaded.unwrap(), query)
}

#[test]
fn an_engine_runs_one_call_and_refuses_a_second() {
    let (_folder, loaded) = package(&[(
        "main.js",
        "export function search() { globalThis.left = (globalThis.left ?? 0) + 1; return [{ title: String(globalThis.left) }]; }",
    )]);
    let package = loaded.unwrap();
    let engine = engine();
    let mut bridge = Unavailable::default();
    let rows = package
        .search_with(&engine, "", MAX_ROWS, timeout(DEADLINE), &mut bridge)
        .unwrap();
    assert_eq!(text(&rows[0]), ("1", ""));
    let refused = failure(package.search_with(&engine, "", MAX_ROWS, timeout(DEADLINE), &mut bridge));
    assert_eq!(refused.code, "engine-error", "{refused:?}");
    let rows = package
        .search_with(
            &Engine::new().unwrap(),
            "",
            MAX_ROWS,
            timeout(DEADLINE),
            &mut bridge,
        )
        .unwrap();
    assert_eq!(text(&rows[0]), ("1", ""));
}

#[test]
fn the_word_count_example_counts_words_and_copies_the_count() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/extensions/word-count-js");
    let package = load(&root).unwrap();
    assert_eq!(
        package.check(&engine(), timeout(DEADLINE)).unwrap(),
        Exports {
            search: true,
            items: false
        }
    );
    let rows = search(&package, "two words").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(text(&rows[0]), ("2 words", ""));
    assert_eq!(rows[0].actions.len(), 1);
    assert_eq!(rows[0].actions[0].effect, RowEffect::Copy { text: "2".into() });
    assert!(search(&package, "   ").unwrap().is_empty());
}

#[test]
fn async_search_lists_relative_imports_and_the_host_module_load() {
    let (_folder, loaded) = package(&[
        (
            "main.js",
            r#"import { apiVersion } from 'dupin';
               import { rows } from './lib/rows.js';
               export const search = async (query, ctx) => ({ type: 'list', items: await rows(query, ctx.limit, apiVersion) });"#,
        ),
        (
            "lib/rows.js",
            r#"import { site } from '../site.mjs';
               export async function rows(query, limit, version) {
                 return [
                   { id: 'docs', title: `Docs for ${query}`, subtitle: `v${version}, ${limit} rows`, url: `${site}?q=${encodeURIComponent(query)}`, text: query },
                   { title: 'Plain' },
                 ];
               }"#,
        ),
        ("site.mjs", "export const site = 'https://example.com/search';"),
        ("notes.txt", "not JavaScript"),
    ]);
    let package = loaded.unwrap();
    let mut names: Vec<_> = package
        .modules
        .keys()
        .filter(|name| *name != HOST_MODULE)
        .collect();
    names.sort();
    assert_eq!(names, ["lib/rows.js", "main.js", "site.mjs"]);
    let rows = package.search("a b", 7, timeout(DEADLINE)).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, "docs");
    assert_eq!(text(&rows[0]), ("Docs for a b", "v5, 7 rows"));
    let effects: Vec<_> = rows[0].actions.iter().map(|action| &action.effect).collect();
    assert_eq!(
        effects,
        [
            &RowEffect::OpenUrl {
                url: "https://example.com/search?q=a%20b".into()
            },
            &RowEffect::Copy { text: "a b".into() },
        ]
    );
    assert_eq!(rows[1].id, "#1");
    assert!(rows[1].actions.is_empty());
}

#[test]
fn the_row_limit_keeps_the_first_rows() {
    let (_folder, loaded) = package(&[(
        "main.js",
        "export function search(query, ctx) { return ['a', 'b', 'c'].map((title) => ({ title: `${title} ${ctx.limit}` })); }",
    )]);
    let rows = loaded.unwrap().search("", 2, timeout(DEADLINE)).unwrap();
    let titles: Vec<_> = rows.iter().map(text).collect();
    assert_eq!(titles, [("a 2", ""), ("b 2", "")]);
}

#[test]
fn a_busy_loop_stops_at_the_deadline() {
    let package = load(&fixture("busy-loop")).unwrap();
    let started = Instant::now();
    let diagnostic = failure(package.search("", MAX_ROWS, timeout(Duration::from_millis(100))));
    assert_eq!(diagnostic.code, "deadline");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn native_backed_work_stops_at_the_deadline() {
    for source in [
        "export function search() { /(a+)+$/.test('a'.repeat(40) + 'b'); return []; }",
        "export function search() { Array.from({ length: 200000 }, (_, i) => -i).sort((a, b) => { for (let i = 0; i < 1000; i++); return a - b; }); return []; }",
        "export async function search() { await new Promise((resolve) => { for (;;); }); }",
    ] {
        let (_folder, loaded) = package(&[("main.js", source)]);
        let started = Instant::now();
        let result = loaded
            .unwrap()
            .search("", MAX_ROWS, timeout(Duration::from_millis(100)));
        assert_eq!(failure(result).code, "deadline", "{source}");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "{source}: {:?}",
            started.elapsed()
        );
    }
}

#[test]
fn cancelling_stops_a_busy_loop_without_an_error() {
    let package = load(&fixture("busy-loop")).unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = cancelled.clone();
    let canceler = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        flag.store(true, Ordering::Release);
    });
    let started = Instant::now();
    let result = package.search(
        "",
        MAX_ROWS,
        Control {
            deadline: (Instant::now() + Duration::from_secs(10)).into(),
            is_cancelled: Box::new(move || cancelled.load(Ordering::Acquire)),
        },
    );
    canceler.join().unwrap();
    assert_eq!(result, Err(RunError::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn an_allocation_spike_hits_the_heap_limit() {
    let package = load(&fixture("allocation-spike")).unwrap();
    let diagnostic = failure(search(&package, ""));
    assert_eq!(diagnostic.code, "memory-limit", "{diagnostic:?}");
}

#[test]
fn deep_recursion_hits_the_stack_limit() {
    let package = load(&fixture("deep-recursion")).unwrap();
    let diagnostic = failure(search(&package, ""));
    assert_eq!(diagnostic.code, "stack-limit", "{diagnostic:?}");
}

#[test]
fn top_level_code_meets_the_same_deadline_and_heap_limit_as_search() {
    let looping = load(&fixture("startup-loop")).unwrap();
    for result in [
        looping
            .check(&engine(), timeout(Duration::from_millis(100)))
            .map(drop),
        looping
            .search("", MAX_ROWS, timeout(Duration::from_millis(100)))
            .map(drop),
    ] {
        let diagnostic = failure(result.map(|()| Vec::new()));
        assert_eq!(diagnostic.code, "deadline", "{diagnostic:?}");
    }
    for name in ["startup-allocation", "startup-allocation-after-await"] {
        let allocating = load(&fixture(name)).unwrap();
        let diagnostic = failure(allocating.check(&engine(), timeout(DEADLINE)).map(|_| Vec::new()));
        assert_eq!(diagnostic.code, "memory-limit", "{name}: {diagnostic:?}");
    }
}

#[test]
fn a_promise_storm_spends_the_job_budget() {
    let package = load(&fixture("promise-storm")).unwrap();
    let diagnostic = failure(search(&package, ""));
    assert_eq!(diagnostic.code, "job-limit", "{diagnostic:?}");
}

#[test]
fn a_promise_that_never_settles_is_reported_at_once() {
    let package = load(&fixture("unsettled-promise")).unwrap();
    let started = Instant::now();
    let diagnostic = failure(search(&package, ""));
    assert_eq!(diagnostic.code, "unsettled", "{diagnostic:?}");
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn oversized_output_is_refused() {
    let package = load(&fixture("oversized-output")).unwrap();
    let diagnostic = failure(search(&package, ""));
    assert_eq!(diagnostic.code, "output-too-large", "{diagnostic:?}");
    assert_eq!(diagnostic.file.as_deref(), Some("main.js"));
    assert!(diagnostic.hint.is_some());
}

#[test]
fn invalid_rows_name_the_field_at_fault() {
    let package = load(&fixture("invalid-rows")).unwrap();
    let diagnostic = failure(search(&package, ""));
    assert_eq!(diagnostic.code, "invalid-field");
    assert_eq!(diagnostic.field.as_deref(), Some("items[1].title"));
    assert_eq!(
        diagnostic.to_string(),
        "main.js: `items[1].title` must be a string, not a number"
    );
    assert_eq!(
        diagnostic.hint.as_deref(),
        Some("Convert values with `String(value)`.")
    );
}

#[test]
fn an_import_outside_the_package_is_refused() {
    let diagnostic = load(&fixture("path-escape")).unwrap_err();
    assert_eq!(diagnostic.code, "import-escape", "{diagnostic:?}");
    assert_eq!(diagnostic.file.as_deref(), Some("main.js"));
    assert_eq!(diagnostic.field.as_deref(), Some("import \"../outside.js\""));

    let (_folder, loaded) = package(&[
        (
            "main.js",
            "export async function search() { await import('./lib/dynamic.js'); return []; }",
        ),
        ("lib/dynamic.js", "await import('../../outside.js');"),
    ]);
    let diagnostic = failure(search(&loaded.unwrap(), ""));
    assert_eq!(diagnostic.code, "import-escape", "{diagnostic:?}");
    assert_eq!(diagnostic.file.as_deref(), Some("lib/dynamic.js"));
}

#[test]
fn a_symlink_out_of_the_package_is_refused_when_loading() {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("package");
    fs::create_dir(&package).unwrap();
    fs::write(package.join("main.js"), "export function search() { return []; }").unwrap();
    symlink(fixture("outside.js"), package.join("outside.js")).unwrap();
    let diagnostic = load(&package).unwrap_err();
    assert_eq!(diagnostic.code, "symlink-escape");
    assert_eq!(diagnostic.file.as_deref(), Some("outside.js"));

    fs::remove_file(package.join("outside.js")).unwrap();
    symlink(root.path(), package.join("parent")).unwrap();
    assert_eq!(load(&package).unwrap_err().code, "symlink-escape");

    fs::remove_file(package.join("parent")).unwrap();
    symlink(&package, package.join("again")).unwrap();
    assert_eq!(load(&package).unwrap_err().code, "symlink-loop");
}

#[test]
fn text_a_guest_chooses_stays_one_short_line_in_diagnostics() {
    let huge = "'x'.repeat(4_000_000) + '\\nnext line\\u001b[31m'";
    for (source, code) in [
        (
            format!("export function search() {{ throw new Error({huge}); }}"),
            "search-threw",
        ),
        (
            format!("export function search() {{ throw {huge}; }}"),
            "search-threw",
        ),
        (
            format!(
                "export function search() {{ const error = new Error('short'); error.name = {huge}; throw error; }}"
            ),
            "search-threw",
        ),
        (
            format!(
                "export function search() {{ const error = new Error('short'); error.stack = '    at f (' + {huge} + ':1:1)'; throw error; }}"
            ),
            "search-threw",
        ),
        (
            format!("throw new Error({huge});\nexport function search() {{}}"),
            "module-threw",
        ),
        (
            format!("export function search() {{ return {{ [{huge}]: 1 }}; }}"),
            "unknown-field",
        ),
    ] {
        let diagnostic = failure(run(&source, ""));
        assert_eq!(diagnostic.code, code, "{diagnostic:?}");
        let line = diagnostic.to_string();
        assert!(line.len() <= 2048, "{code}: {} bytes", line.len());
        assert!(!line.chars().any(char::is_control), "{code}: {line:?}");
    }

    let diagnostic = failure(run(
        "export function search() { throw new Error('first\\nsecond'); }",
        "",
    ));
    assert_eq!(diagnostic.message, "search threw Error: first\\nsecond");
}

#[test]
fn the_log_form_of_a_diagnostic_keeps_none_of_the_guests_text() {
    for source in [
        "export function search(query) { throw new Error(query); }",
        "export function search(query) { return { [query]: 1 }; }",
        "export function search(query) { const error = new Error(query); error.stack = '    at f (' + query + '.js:3:7)'; throw error; }",
    ] {
        let diagnostic = failure(run(source, "secret-query"));
        assert!(diagnostic.to_string().contains("secret-query"), "{diagnostic:?}");
        let logged = diagnostic.for_log().to_string();
        assert!(!logged.contains("secret"), "{logged}");
        assert!(logged.starts_with(diagnostic.code.as_ref()), "{logged}");
    }
}

#[test]
fn a_throwing_search_reports_the_error_and_where_it_was_thrown() {
    let package = load(&fixture("throwing-search")).unwrap();
    let diagnostic = failure(search(&package, "it"));
    assert_eq!(diagnostic.code, "search-threw");
    assert_eq!(diagnostic.message, "search threw Error: no answer for it");
    assert_eq!(
        (diagnostic.file.as_deref(), diagnostic.line),
        (Some("main.js"), Some(2))
    );
}

#[test]
fn imports_other_than_package_files_and_dupin_are_refused() {
    for (import, code) in [
        ("node:fs", "import-unavailable"),
        ("std", "import-unavailable"),
        ("os", "import-unavailable"),
        ("https://example.com/x.js", "import-unavailable"),
        ("/etc/passwd", "import-unavailable"),
        ("./missing.js", "import-missing"),
        ("./util", "import-missing"),
    ] {
        let source = format!("import * as x from '{import}'; export function search() {{ return []; }}");
        let (_folder, loaded) = package(&[("main.js", &source), ("util.js", "")]);
        let diagnostic = loaded.unwrap_err();
        assert_eq!(diagnostic.code, code, "{import}: {diagnostic:?}");
        assert!(diagnostic.hint.is_some());
    }
    let (_folder, loaded) = package(&[(
        "main.js",
        "import { apiVersion } from 'dupin'; export const search = () => [{ title: `${apiVersion}` }];",
    )]);
    assert_eq!(search(&loaded.unwrap(), "").unwrap()[0].title, "5");
}

#[test]
fn no_ambient_host_apis_are_defined() {
    let rows = run(
        r#"export function search() {
             const names = ['std', 'os', 'require', 'process', 'fetch', 'setTimeout', 'XMLHttpRequest', 'print', 'scriptArgs'];
             return names.filter((name) => typeof globalThis[name] !== 'undefined').map((title) => ({ title }));
           }"#,
        "",
    )
    .unwrap();
    assert!(rows.is_empty(), "{rows:?}");
}

#[test]
fn package_and_result_problems_carry_codes_fields_and_hints() {
    for (source, code, field) in [
        ("export function search() { return 'x'; }", "invalid-result", None),
        (
            "export function search() { return { items: 1 }; }",
            "invalid-field",
            Some("items"),
        ),
        (
            "export function search() { return { type: 'detail', items: [] }; }",
            "invalid-field",
            Some("type"),
        ),
        (
            "export function search() { return { rows: [] }; }",
            "unknown-field",
            Some("rows"),
        ),
        (
            "export function search() { return [1]; }",
            "invalid-item",
            Some("items[0]"),
        ),
        (
            "export function search() { return [{}]; }",
            "missing-field",
            Some("items[0].title"),
        ),
        (
            "export function search() { return [{ title: 'a', icon: '../x.png' }]; }",
            "invalid-field",
            Some("items[0].icon"),
        ),
        (
            "export function search() { return [{ title: 'a', icon: 'sf:../moon' }]; }",
            "invalid-field",
            Some("items[0].icon"),
        ),
        (
            "export function search() { return [{ title: 'a', icon: 'sf:' }]; }",
            "invalid-field",
            Some("items[0].icon"),
        ),
        (
            "export function search() { return [{ title: 'a', keywords: ['b'] }]; }",
            "unknown-field",
            Some("items[0].keywords"),
        ),
        (
            "export function search() { return [{ title: 'a', badges: [] }]; }",
            "unknown-field",
            Some("items[0].badges"),
        ),
        (
            "export function search() { return [{ title: 'a', detail: { markdown: 'x'.repeat(32769) } }]; }",
            "field-too-long",
            Some("items[0].detail.markdown"),
        ),
        (
            "export function search() { return [{ title: 'a', detail: { html: '<b>' } }]; }",
            "unknown-field",
            Some("items[0].detail.html"),
        ),
        (
            "export function search() { return [{ title: 'a', detail: { metadata: [{ label: 'x' }] } }]; }",
            "missing-field",
            Some("items[0].detail.metadata[0]"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', copy: 'a', open: 'https://a.example' }] }]; }",
            "invalid-field",
            Some("items[0].actions[0]"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', run: 'not a name' }] }]; }",
            "invalid-field",
            Some("items[0].actions[0].run"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', run: 'go', data: () => 1 }] }]; }",
            "invalid-field",
            Some("items[0].actions[0].data"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', open: 'file:///' }] }]; }",
            "invalid-url",
            Some("items[0].actions[0].open"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', open: 'held://0' }] }]; }",
            "invalid-url",
            Some("items[0].actions[0].open"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', open: 'held://one' }] }]; }",
            "invalid-url",
            Some("items[0].actions[0].open"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', open: 'https://a.example', confirm: 'Sure?' }] }]; }",
            "unknown-field",
            Some("items[0].actions[0].confirm"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', copy: 'a', alternate: true }, { title: 'y', open: 'https://a.example', alternate: true }] }]; }",
            "invalid-field",
            Some("items[0].actions[1].alternate"),
        ),
        (
            "export function search() { return [{ title: 'a', url: 'https://a.example', actions: Array.from({ length: 8 }, () => ({ title: 'x', copy: 'y' })) }]; }",
            "invalid-field",
            Some("items[0].actions"),
        ),
        (
            "export function search() { return { sections: [{ title: 'S', items: [{ id: 'a', title: 'a' }] }, { title: 'T', items: [{ id: 'a', title: 'b' }] }] }; }",
            "duplicate-id",
            Some("sections[1].items[0].id"),
        ),
        (
            "export function search() { return { items: [], sections: [] }; }",
            "invalid-field",
            Some("items"),
        ),
        (
            "export function search() { return [{ title: 'a\\nb' }]; }",
            "invalid-field",
            Some("items[0].title"),
        ),
        (
            "export function search() { return [{ title: 'a', text: '' }]; }",
            "invalid-field",
            Some("items[0].text"),
        ),
        (
            "export function search() { return [{ title: 'a', url: 'file:///etc/passwd' }]; }",
            "invalid-url",
            Some("items[0].url"),
        ),
        (
            "export function search() { return [{ title: 'a', url: 'javascript:alert(1)' }]; }",
            "invalid-url",
            Some("items[0].url"),
        ),
        (
            "export function search() { return [{ title: 'a', url: 'dict://' }]; }",
            "invalid-url",
            Some("items[0].url"),
        ),
        (
            "export function search() { return [{ title: 'a', actions: [{ title: 'x', open: 'dict://two words' }] }]; }",
            "invalid-url",
            Some("items[0].actions[0].open"),
        ),
        (
            "export function search() { return [{ title: 'x'.repeat(513) }]; }",
            "field-too-long",
            Some("items[0].title"),
        ),
        (
            "export function search() { return [{ id: 'a', title: 'a' }, { id: 'a', title: 'b' }]; }",
            "duplicate-id",
            Some("items[1].id"),
        ),
        (
            "export function search() { return Array.from({ length: 51 }, () => ({ title: 'a' })); }",
            "too-many-rows",
            None,
        ),
        ("export const search = 1;", "missing-search", None),
        ("export function find() { return []; }", "missing-search", None),
        (
            "throw new TypeError('top level');\nexport function search() {}",
            "module-threw",
            None,
        ),
        (
            "export function search() { return [{ get title() { throw new Error('getter'); } }]; }",
            "search-threw",
            None,
        ),
        (
            "export function search() { return Promise.reject(new RangeError('later')); }",
            "search-threw",
            None,
        ),
    ] {
        let diagnostic = failure(run(source, ""));
        assert_eq!(
            (diagnostic.code.as_ref(), diagnostic.field.as_deref()),
            (code, field),
            "{source}: {diagnostic:?}"
        );
        assert!(diagnostic.hint.is_some(), "{source}: {diagnostic:?}");
        assert!(diagnostic.file.is_some(), "{source}: {diagnostic:?}");
    }
}

#[test]
fn syntax_errors_and_missing_entries_are_reported_when_loading() {
    let (_folder, loaded) = package(&[("main.js", "export function search() {\n  return [;\n}")]);
    let diagnostic = loaded.unwrap_err();
    assert_eq!(diagnostic.code, "syntax-error");
    assert_eq!(
        (diagnostic.file.as_deref(), diagnostic.line),
        (Some("main.js"), Some(2))
    );

    let (_folder, loaded) = package(&[
        ("main.js", "export function search() { return []; }"),
        ("helper.js", "const = 1;"),
    ]);
    assert_eq!(loaded.unwrap_err().file.as_deref(), Some("helper.js"));

    let (_folder, loaded) = package(&[("index.js", "export function search() { return []; }")]);
    let diagnostic = loaded.unwrap_err();
    assert_eq!(
        (diagnostic.code.as_ref(), diagnostic.file.as_deref()),
        ("missing-entry", Some("main.js"))
    );

    let (_folder, loaded) = package(&[("main.js", "\u{feff}export function search() { return []; }")]);
    assert!(loaded.is_ok());
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("main.js"), [0xff, 0xfe]).unwrap();
    assert_eq!(load(folder.path()).unwrap_err().code, "not-utf8");
}

#[test]
fn each_call_starts_from_fresh_globals() {
    let (_folder, loaded) = package(&[(
        "main.js",
        "let calls = 0; export function search() { calls += 1; globalThis.seen = (globalThis.seen ?? 0) + 1; return [{ title: `${calls} ${globalThis.seen}` }]; }",
    )]);
    let package = loaded.unwrap();
    for _ in 0..3 {
        let rows = search(&package, "").unwrap();
        assert_eq!(text(&rows[0]), ("1 1", ""));
    }
}

#[test]
fn the_location_parser_reads_quickjs_frames() {
    assert_eq!(
        location("    at search (main.js:3:9)\n    at <eval>"),
        Some(("main.js".into(), 3, 9))
    );
    assert_eq!(
        location("    at lib/a.js:10:2\n"),
        Some(("lib/a.js".into(), 10, 2))
    );
    assert_eq!(location("    at search (native)\n"), None);
}

#[test]
fn compiling_stops_at_its_deadline_or_when_cancelled() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(
        folder.path().join(DEFAULT_ENTRY),
        "export function search() { return []; }",
    )
    .unwrap();
    let sources = Sources::read(folder.path(), DEFAULT_ENTRY).unwrap();
    let expired = Control {
        deadline: Instant::now().into(),
        is_cancelled: Box::new(|| false),
    };
    match Package::compile(sources.clone(), expired) {
        Err(RunError::Failed(diagnostic)) => assert_eq!(
            (diagnostic.code.as_ref(), diagnostic.file.as_deref()),
            ("deadline", Some("main.js"))
        ),
        other => panic!("expected a deadline, got {other:?}"),
    }
    let cancelled = Control {
        deadline: (Instant::now() + DEADLINE).into(),
        is_cancelled: Box::new(|| true),
    };
    assert_eq!(
        Package::compile(sources, cancelled).unwrap_err(),
        RunError::Cancelled
    );
}

#[test]
fn source_nested_too_deeply_to_compile_is_reported_where_it_is() {
    let depth = 200_000;
    let source = format!(
        "export const nested = {}0{};",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let (_folder, loaded) = package(&[
        ("lib.js", &source),
        (
            "main.js",
            "import './lib.js'; export function search() { return []; }",
        ),
    ]);
    let diagnostic = loaded.unwrap_err();
    assert_eq!(
        (diagnostic.code.as_ref(), diagnostic.file.as_deref()),
        ("stack-limit", Some("lib.js")),
        "{diagnostic:?}"
    );

    let typescript = format!(
        "export const nested: unknown = {}0{};",
        "[".repeat(depth),
        "]".repeat(depth)
    );
    let sources = Sources::new(
        "main.ts".into(),
        vec![
            ("lib.ts".to_owned(), typescript.into_bytes()),
            (
                "main.ts".to_owned(),
                b"import './lib.ts'; export function search(): [] { return []; }".to_vec(),
            ),
        ],
    )
    .unwrap();
    let Err(RunError::Failed(diagnostic)) = Package::compile(sources, timeout(DEADLINE)) else {
        panic!("a TypeScript module nested {depth} deep compiled");
    };
    assert_eq!(
        (diagnostic.code.as_ref(), diagnostic.file.as_deref()),
        ("stack-limit", Some("lib.ts")),
        "{diagnostic:?}"
    );
}

#[test]
fn sources_from_another_process_meet_the_same_limits() {
    let file = |name: &str, bytes: &[u8]| (name.to_owned(), bytes.to_vec());
    assert!(Sources::new("main.js".into(), vec![file("main.js", b"export {};")]).is_ok());
    assert_eq!(
        Sources::new("main.js".into(), vec![file("other.js", b"")])
            .unwrap_err()
            .code,
        "missing-entry"
    );
    assert_eq!(
        Sources::new("main.js".into(), vec![file("main.js", &[0xff])])
            .unwrap_err()
            .code,
        "not-utf8"
    );
    let half = vec![b' '; 2 * 1024 * 1024 + 1];
    assert_eq!(
        Sources::new(
            "main.js".into(),
            vec![file("main.js", &half), file("lib.js", &half)]
        )
        .unwrap_err()
        .code,
        "package-too-large"
    );
    let many = Vec::from_fn(256 + 1, |index| file(&format!("{index}.js"), b""));
    assert_eq!(
        Sources::new("0.js".into(), many).unwrap_err().code,
        "too-many-files"
    );
}

#[test]
fn an_environment_fixes_the_clock_and_random_numbers_from_module_load_on() {
    let source = "const loaded = Date.now();\n\
        export function search() {\n\
        \tconst made = new Date();\n\
        \tconst parts = [loaded, made.getTime(), made instanceof Date, made.constructor === Date, new Date(0).toISOString(), Date(), Math.random(), Math.random()];\n\
        \treturn [{ title: parts.join('|') }];\n\
        }\n";
    let (_folder, loaded) = package(&[("main.js", source)]);
    let package = loaded.unwrap();
    let environment = Environment {
        now: 1_767_225_600_000,
        seed: 7,
    };
    let title = |environment: Option<&Environment>| {
        let rows = package
            .with_environment(environment.copied())
            .search("", MAX_ROWS, timeout(DEADLINE))
            .unwrap();
        rows[0].title.clone()
    };
    let fixed = title(Some(&environment));
    assert_eq!(fixed, title(Some(&environment)));
    let parts: Vec<&str> = fixed.split('|').collect();
    assert_eq!(
        &parts[..5],
        [
            "1767225600000",
            "1767225600000",
            "true",
            "true",
            "1970-01-01T00:00:00.000Z"
        ]
    );
    assert!(parts[5].contains("2026"), "{fixed}");
    assert_ne!(parts[6], parts[7]);
    assert_ne!(
        fixed,
        title(Some(&Environment {
            seed: 8,
            ..environment
        }))
    );
    assert_ne!(title(None).split('|').next(), Some("1767225600000"));
}

#[test]
fn rows_open_web_urls_dictionary_words_and_calendar_reminder_and_contact_links_only() {
    use crate::row::{Source, is_openable};
    for url in [
        "https://example.com/",
        "dict://serendipity",
        "dict://a%20b%2F%23%C3%A9",
    ] {
        assert!(is_openable(url, Source::Search), "{url}");
        assert!(is_openable(url, Source::Items), "{url}");
    }
    for url in [
        "ical://ekevent/20261123T100000Z/7F3C%3A1?method=show&options=more",
        "ical://ekevent/shared%2Fmeeting%3F?method=show&options=more",
        "addressbook://410FE041-5C4E-48DA-B4DE-04C15EA3DBAC:ABPerson",
        "mailto:ada@example.com",
        "mailto:o%27brien+tag@example.co.uk",
        "tel:+442079460000",
        "tel:112",
        "facetime:+442079460000",
        "x-apple-reminderkit://REMCDReminder/5E3B9C1A-4F2D-4C1B-9E7A-2B6D8F0C1A3E",
    ] {
        assert!(is_openable(url, Source::Search), "{url}");
        assert!(!is_openable(url, Source::Items), "{url}");
    }
    for url in [
        "dict://",
        "dict://a b",
        "DICT://run",
        "ical://ekevent/?method=show&options=more",
        "ical://ekevent/a b?method=show&options=more",
        "ical://ekevent/a?method=edit",
        "ical://calendar/a?method=show&options=more",
        "x-apple-reminderkit://REMCDReminder/",
        "x-apple-reminderkit://REMCDReminder/a b",
        "x-apple-reminderkit://REMCDReminder/a?edit",
        "x-apple-reminderkit://REMCDList/a",
        "webcal://example.com/feed.ics",
        "addressbook://",
        "addressbook://a/b",
        "mailto:",
        "mailto:nobody",
        "mailto:a@example.com?body=hi",
        "mailto:a@example.com,b@example.com",
        "tel:",
        "tel:+",
        "tel:555 0100",
        "tel:555;ext=1",
        "facetime-audio:+15550100",
        "sms:+15550100",
        "x-apple.systempreferences:com.apple.preference.security",
        "file:///etc/passwd",
    ] {
        assert!(!is_openable(url, Source::Search), "{url}");
        assert!(!is_openable(url, Source::Items), "{url}");
    }
}

mod host;
mod sdk;
mod views;
