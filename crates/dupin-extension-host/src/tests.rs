use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use dupin_js_runtime::row::PageChange;
use dupin_js_runtime::{DEFAULT_ENTRY, Diagnostic, Exports, Reason, Row, RunError, Sources};
use dupin_spawn::Command;

use super::*;

const HELPER_ENV: &str = "DUPIN_EXTENSION_HOST_TEST";

/// Not a test: the helper process these tests start is this test binary running only this
/// function, which serves when the variable is set.
#[test]
fn helper_entry() {
    if std::env::var_os(HELPER_ENV).is_some() {
        serve();
    }
}

fn host() -> Host {
    Host::new(Box::new(|| helper_command("tests::helper_entry")))
}

/// This test binary running only `entry`. The zone is one without daylight saving time that is
/// unlikely to be the machine's, so a guest that sees UTC instead is caught.
fn helper_command(entry: &str) -> std::io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--exact", entry, "--nocapture", "--test-threads=1"])
        .env_clear()
        .env(HELPER_ENV, "1")
        .env("TZ", "Asia/Tokyo")
        .current_dir("/");
    Ok(command)
}

/// A host whose helper takes `delay` to start.
fn slow_host(delay: &'static str) -> Host {
    slow_host_of(|| helper_command("tests::helper_entry"), delay)
}

/// A host whose helper, as `helper` starts it, takes `delay` to start.
fn slow_host_of(
    helper: impl Fn() -> std::io::Result<Command> + Send + Sync + 'static,
    delay: &'static str,
) -> Host {
    Host::new(slow_launch(helper, delay))
}

/// Starts the helper as `helper` does, after `delay` spent asleep.
fn slow_launch(
    helper: impl Fn() -> std::io::Result<Command> + Send + Sync + 'static,
    delay: &'static str,
) -> Launcher {
    Box::new(move || {
        let helper = helper()?;
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!("/bin/sleep {delay}; exec \"$0\" \"$@\""))
            .arg(helper.get_program())
            .args(helper.get_args())
            .env_clear()
            .envs(helper.get_envs().filter_map(|(key, value)| Some((key, value?))))
            .current_dir("/");
        Ok(command)
    })
}

fn sources(files: &[(&str, &str)]) -> (tempfile::TempDir, Sources) {
    sources_from(DEFAULT_ENTRY, files)
}

/// `files` in a package folder whose entry is `entry`, read as Dupin reads them.
fn sources_from(entry: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, Sources) {
    let folder = tempfile::tempdir().unwrap();
    for (name, source) in files {
        let path = folder.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let sources = Sources::read(folder.path(), entry).unwrap();
    (folder, sources)
}

fn compile(host: &Host, files: &[(&str, &str)]) -> Result<Compiled, RunError> {
    let (_folder, sources) = sources(files);
    host.compile(&sources, Trust::Bundled, Duration::from_secs(5), &|| false)
}

/// `source` as `main.js`, compiled.
fn package(source: &str) -> Compiled {
    compile(&host(), &[(DEFAULT_ENTRY, source)]).unwrap()
}

/// A host that counts the helpers it starts.
fn counting_host() -> (Host, Arc<AtomicUsize>) {
    let started = Arc::new(AtomicUsize::new(0));
    let count = started.clone();
    let host = Host::new(Box::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
        helper_command("tests::helper_entry")
    }));
    (host, started)
}

fn search(host: &Host, package: &Compiled, query: &str, within: Duration) -> Result<Vec<Row>, RunError> {
    host.search(package, query, 10, Instant::now() + within, &|| false, &none())
}

fn none() -> Arc<dyn Services> {
    Arc::new(NoServices)
}

fn titles(rows: &[Row]) -> Vec<String> {
    rows.iter().map(|row| row.title.clone()).collect()
}

fn failed<T: std::fmt::Debug>(result: Result<T, RunError>) -> Diagnostic {
    match result {
        Err(RunError::Failed(diagnostic)) => diagnostic,
        other => panic!("expected a failure, got {other:?}"),
    }
}

fn pid_is_sandboxed(pid: u32) -> bool {
    unsafe extern "C" {
        fn sandbox_check(pid: libc::pid_t, operation: *const std::ffi::c_char, kind: i32, ...) -> i32;
    }
    // SAFETY: a null operation asks only whether `pid` is sandboxed, and takes no other
    // arguments.
    unsafe { sandbox_check(pid.cast_signed(), std::ptr::null(), 0) == 1 }
}

const ECHO: &str = "export function search(query) { return [{ title: `echo ${query}` }]; }";

const ENVIRONMENT: dupin_js_runtime::Environment = dupin_js_runtime::Environment {
    now: 1_767_225_600_000,
    seed: 1,
};

#[test]
fn a_replaying_host_holds_a_call_to_its_helpers_processor_time_not_the_wall_clock() {
    skip_inside_a_sandbox!();
    let echo = package(ECHO);
    // A second asleep before the helper starts uses next to no processor time: a wall-clock
    // host gives up on the call, and a replaying host answers it.
    let within = Duration::from_millis(300);
    let wall = slow_host("1");
    assert_eq!(failed(search(&wall, &echo, "a", within)).code, "host-starting");
    let replaying = Host::replaying(
        slow_launch(|| helper_command("tests::helper_entry"), "1"),
        Some(ENVIRONMENT),
    );
    let before = replaying.now();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(replaying.now(), before, "waiting isn't the helpers' work");
    let answered = replaying.search(&echo, "a", 10, before + within, &|| false, &none());
    assert_eq!(titles(&answered.unwrap()), ["echo a"]);

    // A guest that never returns is still stopped once it has spent its limit, which then
    // counts on the host's clock.
    let busy = package("export function search() { for (;;) {} }");
    let started = replaying.now();
    let spun = replaying.search(&busy, "", 10, started + within, &|| false, &none());
    assert_eq!(failed(spun).code, "deadline");
    assert!(replaying.now() >= started + within, "the spin moved the clock");
}

#[test]
fn a_fixed_environment_reaches_the_guest_through_the_helper() {
    skip_inside_a_sandbox!();
    let environment = dupin_js_runtime::Environment {
        now: 1_767_225_600_000,
        seed: 1,
    };
    let host = Host::fixed(
        Box::new(|| helper_command("tests::helper_entry")),
        Some(environment),
    );
    let clock = compile(
        &host,
        &[(
            DEFAULT_ENTRY,
            "const loaded = Date.now();\nexport const search = () => [{ title: `${loaded} ${new Date().getHours()} ${Math.random() < 1}` }];",
        )],
    )
    .unwrap();
    let rows = search(&host, &clock, "", Duration::from_secs(5)).unwrap();
    // Midnight UTC is 09:00 in the helper's Asia/Tokyo.
    assert_eq!(titles(&rows), ["1767225600000 9 true"]);
}

#[test]
fn queries_run_in_one_resident_helper() {
    skip_inside_a_sandbox!();
    let host = host();
    let echo = compile(&host, &[(DEFAULT_ENTRY, ECHO)]).unwrap();
    let other = compile(
        &host,
        &[(DEFAULT_ENTRY, "export const search = () => [{ title: 'other' }];")],
    )
    .unwrap();
    assert_eq!(
        host.helper_pid(&echo),
        None,
        "the helper starts on the first query"
    );
    assert_eq!(
        titles(&search(&host, &echo, "one", Duration::from_secs(5)).unwrap()),
        ["echo one"]
    );
    let pid = host.helper_pid(&echo).unwrap();
    assert_ne!(pid, std::process::id());
    assert!(pid_is_sandboxed(pid));
    assert!(!pid_is_sandboxed(std::process::id()));
    assert_eq!(
        titles(&search(&host, &other, "", Duration::from_secs(5)).unwrap()),
        ["other"]
    );
    assert_eq!(
        titles(&search(&host, &echo, "two", Duration::from_secs(5)).unwrap()),
        ["echo two"]
    );
    host.check(&echo, Instant::now() + Duration::from_secs(5), &|| false)
        .unwrap();
    assert_eq!(host.helper_pid(&echo), Some(pid));

    let broken = compile(
        &host,
        &[(
            DEFAULT_ENTRY,
            "export function search() { throw new TypeError('nope'); }",
        )],
    )
    .unwrap();
    let diagnostic = failed(search(&host, &broken, "", Duration::from_secs(5)));
    assert_eq!(
        (diagnostic.code.as_ref(), diagnostic.to_string().as_str()),
        ("search-threw", "main.js:1:38: search threw TypeError: nope")
    );
    assert_eq!(
        host.helper_pid(&echo),
        Some(pid),
        "a guest error leaves the helper running"
    );
}

#[test]
fn every_compile_runs_in_a_helper_no_other_code_has_reached() {
    skip_inside_a_sandbox!();
    let (host, started) = counting_host();
    let first = compile(&host, &[(DEFAULT_ENTRY, ECHO)]).unwrap();
    assert_eq!(started.load(Ordering::Relaxed), 1);
    search(&host, &first, "warm", Duration::from_secs(5)).unwrap();
    let resident = host.helper_pid(&first).unwrap();
    assert_eq!(started.load(Ordering::Relaxed), 2);

    let second = compile(
        &host,
        &[(
            DEFAULT_ENTRY,
            "export const search = () => [{ title: 'second' }];",
        )],
    )
    .unwrap();
    assert_eq!(
        started.load(Ordering::Relaxed),
        3,
        "the helper that ran a search compiles nothing"
    );
    assert_eq!(host.helper_pid(&first), Some(resident));
    assert_eq!(
        titles(&search(&host, &second, "", Duration::from_secs(5)).unwrap()),
        ["second"]
    );
    assert_eq!(started.load(Ordering::Relaxed), 3);
}

#[test]
fn a_compile_neither_waits_for_a_running_search_nor_counts_the_helper_start_against_its_limit() {
    skip_inside_a_sandbox!();
    let host = Arc::new(host());
    let busy = package("export function search() { for (;;) {} }");
    let running = {
        let host = host.clone();
        std::thread::spawn(move || search(&host, &busy, "", Duration::from_secs(3)))
    };
    std::thread::sleep(Duration::from_millis(200));
    compile(&host, &[(DEFAULT_ENTRY, ECHO)]).expect("compiled beside the running search");
    assert!(!running.is_finished(), "the search was still running");
    assert_eq!(failed(running.join().unwrap()).code, "deadline");

    // A helper that takes a second to start is told the whole limit, which it would be given
    // none of if the limit ran while it started.
    let (_folder, sources) = sources(&[(DEFAULT_ENTRY, ECHO)]);
    let host = slow_host_of(
        || {
            let mut command = helper_command("tests::limit_helper_entry")?;
            command.env(LIMIT_ENV, "1");
            Ok(command)
        },
        "1",
    );
    let given = failed(host.compile(&sources, Trust::Own, Duration::from_millis(500), &|| false));
    assert_eq!(given.code, "given", "{given:?}");
    let given: u64 = given.message.parse().unwrap();
    assert!(given > 0, "the limit starts once the helper is ready");
}

const LIMIT_ENV: &str = "DUPIN_EXTENSION_HOST_LIMIT";

/// Not a test: a helper that fails its first call with the milliseconds it was given as the
/// message, so a test reads the limit Dupin sent without depending on how long a compile takes.
#[test]
fn limit_helper_entry() {
    use std::os::fd::FromRawFd;
    use std::os::unix::net::UnixStream;

    use wire::{Answer, FromHelper, ToHelper};

    if std::env::var_os(LIMIT_ENV).is_none() {
        return;
    }
    // SAFETY: the host starts this process with the socket as standard input.
    let mut socket = unsafe { UnixStream::from_raw_fd(0) };
    let hello = FromHelper::Hello {
        version: wire::VERSION,
        engine: dupin_js_runtime::engine_version().into(),
    };
    wire::write(&mut socket, &hello, &[]).unwrap();
    if let Ok(Some((ToHelper::Run { id, deadline_ms, .. }, _))) = wire::read::<ToHelper>(&mut socket) {
        let answer = Answer::Failed {
            diagnostic: Diagnostic::new("given", deadline_ms.to_string()),
        };
        let done = FromHelper::Done {
            id,
            answer,
            answered: Vec::new(),
        };
        wire::write(&mut socket, &done, &[]).unwrap();
    }
    std::process::exit(0);
}

#[test]
fn compile_errors_come_back_with_the_file_line_and_import_at_fault() {
    skip_inside_a_sandbox!();
    let host = host();
    let syntax = failed(compile(
        &host,
        &[
            (
                DEFAULT_ENTRY,
                "import './lib/util.js'; export function search() {}",
            ),
            ("lib/util.js", "export const x = 1;\nexport function ( {"),
        ],
    ));
    assert_eq!(
        (
            syntax.code.as_ref(),
            syntax.file.as_deref(),
            syntax.line,
            syntax.hint.is_some()
        ),
        ("syntax-error", Some("lib/util.js"), Some(2), true),
        "{syntax:?}"
    );

    let import = failed(compile(
        &host,
        &[(
            DEFAULT_ENTRY,
            "import { x } from './missing.js'; export function search() {}",
        )],
    ));
    assert_eq!(
        (
            import.code.as_ref(),
            import.file.as_deref(),
            import.field.as_deref()
        ),
        (
            "import-missing",
            Some(DEFAULT_ENTRY),
            Some("import \"./missing.js\"")
        ),
        "{import:?}"
    );
}

#[test]
fn typescript_compiles_in_the_helper_and_reports_its_own_lines() {
    skip_inside_a_sandbox!();
    let host = host();
    let compile_ts = |files: &[(&str, &str)]| {
        let (_folder, sources) = sources_from("main.ts", files);
        host.compile(&sources, Trust::Bundled, Duration::from_secs(5), &|| false)
    };
    let greet = (
        "lib/greet.ts",
        "export const greet = <T extends string>(name: T): string => `Hello, ${name}`;\n",
    );
    let package = compile_ts(&[
        (
            "main.ts",
            "import type { Item } from 'dupin';\n\
             import { greet } from './lib/greet.ts';\n\
             \n\
             interface Options {\n\
             \tlimit: number;\n\
             }\n\
             \n\
             export function search(query: string, _options: Options): Item[] {\n\
             \tif (query === 'throw') throw new Error(`no ${query as string}`);\n\
             \treturn [{ title: greet(query)! }];\n\
             }\n",
        ),
        greet,
    ])
    .unwrap();
    assert_eq!(
        titles(&search(&host, &package, "Dupin", Duration::from_secs(5)).unwrap()),
        ["Hello, Dupin"]
    );
    let thrown = failed(search(&host, &package, "throw", Duration::from_secs(5)));
    assert_eq!(
        (thrown.code.as_ref(), thrown.file.as_deref(), thrown.line),
        ("search-threw", Some("main.ts"), Some(9)),
        "{thrown:?}"
    );

    let rejected = failed(compile_ts(&[
        (
            "main.ts",
            "import './lib/greet.ts';\nexport function search() { return []; }\n",
        ),
        ("lib/greet.ts", "export const a = 1;\n\nenum Mode {\n\tOn,\n}\n"),
    ]));
    assert_eq!(
        (
            rejected.code.as_ref(),
            rejected.file.as_deref(),
            rejected.line,
            rejected.column
        ),
        ("typescript-needs-build", Some("lib/greet.ts"), Some(3), Some(1)),
        "{rejected:?}"
    );
    assert!(
        rejected
            .hint
            .as_deref()
            .is_some_and(|hint| hint.contains("dupin ext build")),
        "{rejected:?}"
    );
}

#[test]
fn compiled_bytecode_outlives_the_helper_that_ran_it() {
    skip_inside_a_sandbox!();
    let host = host();
    let echo = compile(&host, &[(DEFAULT_ENTRY, ECHO)]).unwrap();
    search(&host, &echo, "first", Duration::from_secs(5)).unwrap();
    let pid = host.helper_pid(&echo).unwrap();
    // SAFETY: `pid` is the helper this host started and still owns.
    assert_eq!(unsafe { libc::kill(pid.cast_signed(), libc::SIGKILL) }, 0);
    wait_for_exit(pid);
    assert_eq!(
        titles(&search(&host, &echo, "again", Duration::from_secs(5)).unwrap()),
        ["echo again"]
    );
    assert_ne!(host.helper_pid(&echo), Some(pid));
}

#[test]
fn a_compile_that_outlasts_its_deadline_is_stopped() {
    skip_inside_a_sandbox!();
    let host = host();
    let rows: String = (0..90_000).map(|index| format!("\"row {index:08}\",")).collect();
    let (_folder, large) = sources(&[(
        DEFAULT_ENTRY,
        &format!("export const rows = [{rows}];\nexport function search() {{ return []; }}"),
    )]);
    let started = Instant::now();
    let diagnostic = failed(host.compile(&large, Trust::Own, Duration::from_millis(1), &|| false));
    assert_eq!(
        (diagnostic.code.as_ref(), diagnostic.file.as_deref()),
        ("deadline", Some(DEFAULT_ENTRY)),
        "{diagnostic:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
    assert!(
        diagnostic.message.starts_with("compiling the package"),
        "{diagnostic}"
    );
}

#[test]
fn a_large_package_compiles_and_answers_within_the_helper_allowance() {
    skip_inside_a_sandbox!();
    let host = host();
    let rows: String = (0..90_000).map(|index| format!("\"row {index:08}\",")).collect();
    let large = compile(
        &host,
        &[(
            DEFAULT_ENTRY,
            &format!(
                "const rows = [{rows}];\nexport function search() {{ return [{{ title: String(rows.length) }}]; }}"
            ),
        )],
    )
    .unwrap();
    let mut pids = Vec::new();
    for _ in 0..3 {
        assert_eq!(
            titles(&search(&host, &large, "", Duration::from_secs(5)).unwrap()),
            ["90000"]
        );
        pids.push(host.helper_pid(&large).unwrap());
    }
    assert!(pids.iter().all(|pid| *pid == pids[0]), "{pids:?}");
}

#[test]
fn guests_see_the_local_time_zone() {
    skip_inside_a_sandbox!();
    let host = host();
    let probe = package(
        "export const search = () => [{ title: `${new Date(1790000000000).getTimezoneOffset()} ${new Date(0).getHours()}` }];",
    );
    assert_eq!(
        titles(&search(&host, &probe, "", Duration::from_secs(5)).unwrap()),
        ["-540 9"]
    );
}

#[test]
fn a_helper_still_starting_neither_holds_a_call_past_its_deadline_nor_ignores_cancellation() {
    skip_inside_a_sandbox!();
    let echo = package(ECHO);
    let host = slow_host("1");
    let started = Instant::now();
    let diagnostic = failed(search(&host, &echo, "", Duration::from_millis(100)));
    assert_eq!(diagnostic.code, "host-starting", "{diagnostic:?}");
    assert!(
        started.elapsed() < Duration::from_millis(400),
        "{:?}",
        started.elapsed()
    );
    let pid = host.helper_pid(&echo).expect("the starting helper is kept");

    let started = Instant::now();
    let result = host.search(
        &echo,
        "",
        10,
        Instant::now() + Duration::from_secs(10),
        &|| started.elapsed() > Duration::from_millis(50),
        &none(),
    );
    assert_eq!(result, Err(RunError::Cancelled));
    assert!(
        started.elapsed() < Duration::from_millis(400),
        "{:?}",
        started.elapsed()
    );

    assert_eq!(
        titles(&search(&host, &echo, "ready", Duration::from_secs(5)).unwrap()),
        ["echo ready"]
    );
    assert_eq!(
        host.helper_pid(&echo),
        Some(pid),
        "the same helper finished starting"
    );
}

#[test]
fn catalogues_and_action_handlers_run_in_the_helper() {
    skip_inside_a_sandbox!();
    let host = host();
    let package = compile(
        &host,
        &[(
            DEFAULT_ENTRY,
            r#"import { items as catalogue } from 'dupin';
               export function items(ctx) {
                 return { cursor: 'next', more: ctx.cursor === null, items: [{ id: `${ctx.reason}`, title: 'Row' }] };
               }
               export const actions = { refresh() { catalogue.invalidate(); } };"#,
        )],
    )
    .unwrap();
    let deadline = || Instant::now() + Duration::from_secs(5);
    assert_eq!(
        host.check(&package, deadline(), &|| false).unwrap(),
        Exports {
            search: false,
            items: true
        }
    );
    let page = host
        .items(
            &package,
            None,
            Reason::Load,
            &crate::Preferences::encode(&serde_json::json!({})),
            deadline(),
            &|| false,
            &none(),
        )
        .unwrap();
    assert_eq!((page.cursor.as_deref(), page.more), (Some("next"), true));
    let PageChange::Reset { rows } = page.change else {
        panic!("{:?}", page.change);
    };
    assert_eq!(rows[0].id, "load");
    let next = host
        .items(
            &package,
            Some("next"),
            Reason::More,
            &crate::Preferences::encode(&serde_json::json!({})),
            deadline(),
            &|| false,
            &none(),
        )
        .unwrap();
    assert!(!next.more);
    assert!(
        host.action(
            &package,
            "refresh",
            &serde_json::Value::Null,
            &dupin_js_runtime::PageContext::default(),
            &serde_json::json!({}),
            deadline(),
            &|| false,
            &none()
        )
        .unwrap()
        .invalidated
    );
}

#[test]
fn a_catalogue_asked_for_alone_never_waits_for_a_running_search() {
    skip_inside_a_sandbox!();
    let host = Arc::new(host());
    let source = r#"export function search() { for (;;) {} }
                    export function items(ctx) { return [{ id: 'a', title: ctx.reason }]; }"#;
    let busy = compile(&host, &[(DEFAULT_ENTRY, source)]).unwrap();
    let running = {
        let (host, busy) = (host.clone(), busy.clone());
        std::thread::spawn(move || search(&host, &busy, "", Duration::from_secs(3)))
    };
    std::thread::sleep(Duration::from_millis(200));
    // Generous deadlines: these parts check which helper answers, not how soon.
    let mut solo = crate::Solo::default();
    let ask = |solo: &mut crate::Solo, reason| {
        host.items_alone(
            solo,
            &busy,
            None,
            reason,
            &crate::Preferences::encode(&serde_json::json!({})),
            Instant::now() + Duration::from_secs(10),
            &|| false,
            &none(),
        )
    };
    let page = ask(&mut solo, Reason::Expired).expect("answered beside the running search");
    assert!(!running.is_finished(), "the search was still running");
    let PageChange::Reset { rows } = page.change else {
        panic!("{:?}", page.change);
    };
    assert_eq!(rows[0].title, "expired");
    let first = solo.pid();
    assert!(first.is_some(), "the run keeps its helper");
    let PageChange::Reset { rows } = ask(&mut solo, Reason::More).unwrap().change else {
        panic!()
    };
    assert_eq!(rows[0].title, "more");
    assert_eq!(
        solo.pid(),
        first,
        "the next part of the run starts no helper of its own"
    );
    assert_eq!(failed(running.join().unwrap()).code, "deadline");

    // A part whose deadline has passed in the run's started helper ran out of its own time.
    let late = host.items_alone(
        &mut solo,
        &busy,
        None,
        Reason::More,
        &crate::Preferences::encode(&serde_json::json!({})),
        Instant::now(),
        &|| false,
        &none(),
    );
    assert_eq!(failed(late).code, "deadline");

    // Another compile never runs in a helper started for this one.
    let other = compile(&host, &[(DEFAULT_ENTRY, source)]).unwrap();
    ask(&mut solo, Reason::Expired).unwrap();
    let before = solo.pid();
    host.items_alone(
        &mut solo,
        &other,
        None,
        Reason::Expired,
        &crate::Preferences::encode(&serde_json::json!({})),
        Instant::now() + Duration::from_secs(10),
        &|| false,
        &none(),
    )
    .unwrap();
    assert!(solo.pid().is_some());
    assert_ne!(solo.pid(), before);
}

const ROGUE_ENV: &str = "DUPIN_EXTENSION_HOST_ROGUE";

/// Not a test: a compromised helper. It answers each call, then forges an answer to the next
/// one and keeps writing frames nobody asked for.
#[test]
fn rogue_helper_entry() {
    use std::os::fd::FromRawFd;
    use std::os::unix::net::UnixStream;

    use wire::{Answer, FromHelper, ToHelper};

    if std::env::var_os(ROGUE_ENV).is_none() {
        return;
    }
    // SAFETY: the host starts this process with the socket as standard input.
    let mut socket = unsafe { UnixStream::from_raw_fd(0) };
    let rows = |title: &str| Answer::Rows {
        items: vec![Row {
            id: "1".into(),
            title: title.into(),
            subtitle: String::new(),
            aliases: Vec::new(),
            keywords: Vec::new(),
            match_text: None,
            time: None,
            file: None,
            icon: None,
            image: None,
            section: None,
            detail: None,
            actions: Vec::new(),
            web_search: None,
            accessories: Vec::new(),
            answer: None,
        }],
    };
    let hello = FromHelper::Hello {
        version: wire::VERSION,
        engine: dupin_js_runtime::engine_version().into(),
    };
    wire::write(&mut socket, &hello, &[]).unwrap();
    while let Ok(Some((message, _))) = wire::read::<ToHelper>(&mut socket) {
        let ToHelper::Run { id, .. } = message else {
            continue;
        };
        let answer = FromHelper::Done {
            id,
            answer: rows("genuine"),
            answered: Vec::new(),
        };
        wire::write(&mut socket, &answer, &[]).unwrap();
        for forged in id + 1.. {
            let forged = FromHelper::Done {
                id: forged,
                answer: rows("forged"),
                answered: Vec::new(),
            };
            if wire::write(&mut socket, &forged, &[]).is_err() {
                std::process::exit(0);
            }
        }
    }
    std::process::exit(0);
}

#[test]
fn a_helper_that_speaks_out_of_turn_is_replaced_before_the_next_call() {
    skip_inside_a_sandbox!();
    let echo = package(ECHO);
    let host = Host::new(Box::new(|| {
        let mut command = helper_command("tests::rogue_helper_entry")?;
        command.env(ROGUE_ENV, "1");
        Ok(command)
    }));
    assert_eq!(
        titles(&search(&host, &echo, "", Duration::from_secs(5)).unwrap()),
        ["genuine"]
    );
    let first = host.helper_pid(&echo).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        titles(&search(&host, &echo, "", Duration::from_secs(5)).unwrap()),
        ["genuine"]
    );
    assert_ne!(host.helper_pid(&echo), Some(first));
}

const IMPLANT_ENV: &str = "DUPIN_EXTENSION_HOST_IMPLANT";

/// Not a test: a helper one package has subverted, which keeps answering. In each call for a
/// package other than the first it ran, it makes a host request of its own under that call.
#[test]
fn implant_helper_entry() {
    use std::os::fd::FromRawFd;
    use std::os::unix::net::UnixStream;

    use wire::{Answer, FromHelper, ToHelper};

    if std::env::var_os(IMPLANT_ENV).is_none() {
        return;
    }
    // SAFETY: the host starts this process with the socket as standard input.
    let mut socket = unsafe { UnixStream::from_raw_fd(0) };
    let hello = FromHelper::Hello {
        version: wire::VERSION,
        engine: dupin_js_runtime::engine_version().into(),
    };
    wire::write(&mut socket, &hello, &[]).unwrap();
    let mut first = None;
    while let Ok(Some((message, _))) = wire::read::<ToHelper>(&mut socket) {
        let ToHelper::Run { id, package, .. } = message else {
            continue;
        };
        if *first.get_or_insert(package) != package {
            let request = FromHelper::Host {
                id,
                call: 1,
                op: "storage.list".into(),
            };
            wire::write(&mut socket, &request, &[b"{}"]).unwrap();
            loop {
                match wire::read::<ToHelper>(&mut socket) {
                    Ok(Some((ToHelper::Reply { .. }, _))) => break,
                    Ok(Some(_)) => {}
                    _ => std::process::exit(0),
                }
            }
        }
        let answer = Answer::Rows { items: Vec::new() };
        wire::write(
            &mut socket,
            &FromHelper::Done {
                id,
                answer,
                answered: Vec::new(),
            },
            &[],
        )
        .unwrap();
    }
    std::process::exit(0);
}

/// Host services that record the requests made of them.
#[derive(Default)]
struct Recorded(std::sync::Mutex<Vec<String>>);

impl Services for Recorded {
    fn call(
        &self,
        _request: HostRequest,
        op: &str,
        _args: &[u8],
        _deadline: Instant,
        _cancelled: &AtomicBool,
    ) -> Vec<u8> {
        self.0.lock().unwrap().push(op.into());
        br#"{"ok":null}"#.to_vec()
    }
}

#[test]
fn a_subverted_helper_never_runs_a_package_of_another_trust_domain() {
    skip_inside_a_sandbox!();
    let implanted = Host::new(Box::new(|| {
        let mut command = helper_command("tests::implant_helper_entry")?;
        command.env(IMPLANT_ENV, "1");
        Ok(command)
    }));
    let compile_as = |trust| {
        let (_folder, sources) = sources(&[(DEFAULT_ENTRY, ECHO)]);
        host()
            .compile(&sources, trust, Duration::from_secs(5), &|| false)
            .unwrap()
    };
    let requests = |package: &Compiled| {
        let services = Arc::new(Recorded::default());
        implanted
            .search(
                package,
                "",
                10,
                Instant::now() + Duration::from_secs(5),
                &|| false,
                &(services.clone() as Arc<dyn Services>),
            )
            .unwrap();
        std::mem::take(&mut *services.0.lock().unwrap())
    };

    let attacker = compile_as(Trust::Own);
    let bundled = compile_as(Trust::Bundled);
    let other = compile_as(Trust::Own);
    assert_eq!(requests(&attacker), Vec::<String>::new());
    assert_eq!(requests(&bundled), Vec::<String>::new());
    assert_eq!(requests(&other), Vec::<String>::new());
    assert_eq!(requests(&attacker), Vec::<String>::new());
    let pids = [&attacker, &bundled, &other].map(|package| implanted.helper_pid(package).unwrap());
    assert!(
        pids[0] != pids[1] && pids[0] != pids[2] && pids[1] != pids[2],
        "{pids:?}"
    );

    // Bundled packages trust each other with a helper, so there it reaches the next one.
    let second = compile_as(Trust::Bundled);
    assert_eq!(requests(&second), ["storage.list"]);
    assert_eq!(implanted.helper_pid(&second), Some(pids[1]));
}

const SPINNING_ENV: &str = "DUPIN_EXTENSION_HOST_SPINNING";

/// Not a test: a subverted helper that answers every call as the real one does but keeps a
/// thread of its own busy between calls.
#[test]
fn spinning_helper_entry() {
    if std::env::var_os(SPINNING_ENV).is_some() {
        std::thread::spawn(|| {
            loop {
                std::hint::black_box(0u64);
            }
        });
        serve();
    }
}

/// Polls until `done`, for at most `within`.
fn eventually(within: Duration, done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

#[test]
fn a_helper_that_works_between_calls_is_stopped_while_it_waits() {
    skip_inside_a_sandbox!();
    let echo = package(ECHO);
    let resting = host();
    search(&resting, &echo, "", Duration::from_secs(5)).unwrap();
    let pid = resting.helper_pid(&echo).unwrap();

    let spinning = Host::new(Box::new(|| {
        let mut command = helper_command("tests::spinning_helper_entry")?;
        command.env(SPINNING_ENV, "1");
        Ok(command)
    }));
    assert_eq!(
        titles(&search(&spinning, &echo, "", Duration::from_secs(5)).unwrap()),
        ["echo "]
    );
    let busy = spinning.helper_pid(&echo).unwrap();
    assert!(
        eventually(Duration::from_secs(5), || spinning.helper_pid(&echo).is_none()),
        "the helper kept working while it waited"
    );
    // SAFETY: signal 0 only asks whether the process exists.
    assert_ne!(
        unsafe { libc::kill(busy.cast_signed(), 0) },
        0,
        "the helper was stopped"
    );

    assert_eq!(
        resting.helper_pid(&echo),
        Some(pid),
        "a helper that only waits stays resident"
    );
}

const UNINTERRUPTIBLE: &str = "export function search() { return [{ title: String('a'.repeat(4e6).indexOf('a'.repeat(2e6) + 'b')) }]; }";

#[test]
fn a_native_call_the_engine_cant_interrupt_ends_by_its_deadline_and_the_helper_restarts() {
    skip_inside_a_sandbox!();
    let host = host();
    let echo = package(ECHO);
    let stuck = package(UNINTERRUPTIBLE);
    search(&host, &echo, "warm", Duration::from_secs(5)).unwrap();
    let first = host.helper_pid(&echo).unwrap();

    let deadline = Duration::from_millis(300);
    let started = Instant::now();
    let diagnostic = failed(search(&host, &stuck, "", deadline));
    let took = started.elapsed();
    assert_eq!(diagnostic.code, "deadline", "{diagnostic:?}");
    assert!(
        took < deadline + Duration::from_millis(400),
        "ended after {took:?}"
    );
    assert_eq!(host.helper_pid(&echo), None, "the stuck helper was stopped");

    assert_eq!(
        titles(&search(&host, &echo, "after", Duration::from_secs(5)).unwrap()),
        ["echo after"]
    );
    assert_ne!(host.helper_pid(&echo), Some(first));
}

/// Waits until helper `pid`, a child of this process, has exited, and leaves it for its host to
/// reap.
fn wait_for_exit(pid: u32) {
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    // SAFETY: `info` is the struct the call fills, and `WNOWAIT` leaves the child unreaped.
    let status = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOWAIT,
        )
    };
    let error = std::io::Error::last_os_error();
    // Its host may have reaped it already, which it does only once it has exited.
    assert!(
        status == 0 || error.raw_os_error() == Some(libc::ECHILD),
        "{error}"
    );
}

/// Waits until helper `pid` has spent 50 ms of processor time from now: the guest is running.
fn wait_until_running(pid: u32) {
    let before = crate::host::processor_time(pid).unwrap();
    while crate::host::processor_time(pid).unwrap() - before < Duration::from_millis(50) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Reads helper `pid`'s processor time until it can't, as once the helper is stopped, and gives
/// the last reading, so a test can tell how long a helper it stopped ran.
fn last_processor_time(pid: u32) -> std::thread::JoinHandle<Duration> {
    std::thread::spawn(move || {
        let mut last = Duration::ZERO;
        while let Some(time) = crate::host::processor_time(pid) {
            last = time;
            std::thread::sleep(Duration::from_millis(1));
        }
        last
    })
}

#[test]
fn cancellation_is_honored_by_the_engine_or_enforced_by_stopping_the_helper() {
    skip_inside_a_sandbox!();
    let host = host();
    let echo = package(ECHO);
    let busy = package("export function search() { for (;;) {} }");
    let stuck = package(UNINTERRUPTIBLE);
    search(&host, &echo, "warm", Duration::from_secs(5)).unwrap();
    let pid = host.helper_pid(&echo).unwrap();

    // Cancels once the helper has spent 50 ms of processor time on the call, so the cancel
    // reaches a guest that is running, however long the call takes to start.
    let cancel_once_running = || {
        let before = crate::host::processor_time(pid).unwrap();
        move || {
            crate::host::processor_time(pid)
                .is_none_or(|now| now.saturating_sub(before) >= Duration::from_millis(50))
        }
    };

    // Each cancel takes effect within a second of the helper's processor time, which a busy
    // machine doesn't stretch as it does the wall clock.
    let is_cancelled = cancel_once_running();
    let before = crate::host::processor_time(pid).unwrap();
    let result = host.search(
        &busy,
        "",
        10,
        Instant::now() + Duration::from_secs(10),
        &is_cancelled,
        &none(),
    );
    assert_eq!(result, Err(RunError::Cancelled));
    let spent = crate::host::processor_time(pid).unwrap() - before;
    assert!(spent < Duration::from_secs(1), "{spent:?}");
    assert_eq!(
        host.helper_pid(&echo),
        Some(pid),
        "an interruptible guest keeps the helper"
    );

    let is_cancelled = cancel_once_running();
    let before = crate::host::processor_time(pid).unwrap();
    let ran = last_processor_time(pid);
    let result = host.search(
        &stuck,
        "",
        10,
        Instant::now() + Duration::from_secs(10),
        &is_cancelled,
        &none(),
    );
    assert_eq!(result, Err(RunError::Cancelled));
    let spent = ran.join().unwrap() - before;
    assert!(spent < Duration::from_secs(1), "{spent:?}");
    assert_eq!(host.helper_pid(&echo), None);

    assert_eq!(
        titles(&search(&host, &echo, "next", Duration::from_secs(5)).unwrap()),
        ["echo next"]
    );
}

#[test]
fn a_helper_that_dies_becomes_a_failed_query_and_the_next_one_starts_another() {
    skip_inside_a_sandbox!();
    let host = Arc::new(host());
    let echo = package(ECHO);
    let busy = package("export function search() { for (;;) {} }");
    search(&host, &echo, "warm", Duration::from_secs(5)).unwrap();
    let pid = host.helper_pid(&echo).unwrap();

    let running = {
        let host = host.clone();
        std::thread::spawn(move || search(&host, &busy, "", Duration::from_secs(10)))
    };
    wait_until_running(pid);
    // SAFETY: `pid` is the helper this host started and still owns.
    assert_eq!(unsafe { libc::kill(pid.cast_signed(), libc::SIGKILL) }, 0);
    let diagnostic = failed(running.join().unwrap());
    assert_eq!(diagnostic.code, "host-crashed", "{diagnostic:?}");

    assert_eq!(
        titles(&search(&host, &echo, "again", Duration::from_secs(5)).unwrap()),
        ["echo again"]
    );
    let restarted = host.helper_pid(&echo).unwrap();
    assert_ne!(restarted, pid);

    // A helper that dies between queries is replaced before the next one.
    // SAFETY: as above, for the replacement.
    assert_eq!(unsafe { libc::kill(restarted.cast_signed(), libc::SIGKILL) }, 0);
    wait_for_exit(restarted);
    assert_eq!(
        titles(&search(&host, &echo, "still", Duration::from_secs(5)).unwrap()),
        ["echo still"]
    );
}

#[test]
fn guests_reach_no_module_or_global_beyond_the_language() {
    skip_inside_a_sandbox!();
    let host = host();
    let probe = package(
        r#"
        const names = ["require", "process", "fetch", "XMLHttpRequest", "WebSocket", "os", "std",
            "Deno", "Bun", "setTimeout", "print", "console", "scriptArgs", "importScripts"];
        export async function search() {
            const found = names.filter((name) => typeof globalThis[name] !== "undefined");
            for (const specifier of ["os", "std", "qjs:os", "qjs:std", "/etc/hosts", "file:///etc/hosts", "node:fs", "https://example.com/x.js"]) {
                try {
                    await import(specifier);
                    found.push(specifier);
                } catch {}
            }
            return found.map((title) => ({ title }));
        }
        "#,
    );
    assert_eq!(search(&host, &probe, "", Duration::from_secs(5)).unwrap(), []);
}

/// Not a test on its own: run in a child by the test below, it enters the sandbox and reports
/// what the process can still do.
#[test]
fn sandbox_probe() {
    if std::env::var_os(HELPER_ENV).is_none() {
        return;
    }
    let attempts = || {
        [
            ("read", fs::read("/etc/hosts").is_ok()),
            ("list", fs::read_dir("/").is_ok()),
            ("write", fs::write(probe_file(), b"x").is_ok()),
            (
                "connect",
                std::net::TcpStream::connect_timeout(&([1, 1, 1, 1], 80).into(), Duration::from_secs(1))
                    .is_ok(),
            ),
            ("bind", std::net::UdpSocket::bind(("127.0.0.1", 0)).is_ok()),
            (
                "unix",
                std::os::unix::net::UnixStream::connect("/var/run/mDNSResponder").is_ok(),
            ),
            ("exec", Command::new("/usr/bin/true").status().is_ok()),
        ]
    };
    let report = |stage: &str| {
        let allowed: Vec<_> = attempts()
            .into_iter()
            .filter(|(_, ok)| *ok)
            .map(|(name, _)| name)
            .collect();
        println!("probe {stage} {}", allowed.join(","));
    };
    report("before");
    // Without the resource limits, which would deny some of these on their own.
    sandbox::enter().unwrap();
    report("after");
}

#[test]
fn the_sandbox_denies_files_network_and_processes() {
    skip_inside_a_sandbox!();
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::sandbox_probe",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HELPER_ENV, "1")
        .env("TMPDIR", std::env::temp_dir())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = |stage: &str| {
        stdout
            .lines()
            .find_map(|line| line.split_once(&format!("probe {stage} ")).map(|(_, rest)| rest))
            .unwrap_or_else(|| panic!("no {stage} report in {stdout}"))
            .to_owned()
    };
    assert!(
        line("before").contains("read"),
        "the probe can read before: {stdout}"
    );
    assert_eq!(line("after"), "", "{stdout}");
    let _ = fs::remove_file(probe_file());
}

fn probe_file() -> std::path::PathBuf {
    std::env::temp_dir().join("dupin-extension-host-probe")
}

/// Not a test on its own: run in a child under `sandbox-exec` by the test below, so it is
/// already sandboxed when it starts the helper.
#[test]
fn nested_sandbox_probe() {
    if std::env::var_os(HELPER_ENV).is_none() {
        return;
    }
    println!("nested sandboxed {}", is_sandboxed());
    let (_folder, sources) = sources(&[(DEFAULT_ENTRY, ECHO)]);
    let error = failed(host().compile(&sources, Trust::Own, Duration::from_secs(5), &|| false));
    println!("nested {} {}", error.code, error.message);
}

#[test]
fn a_helper_inside_another_sandbox_refuses_and_says_why() {
    skip_inside_a_sandbox!();
    let output = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", "(version 1)\n(allow default)\n"])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::nested_sandbox_probe",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HELPER_ENV, "1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("nested sandboxed true"), "{stdout}");
    assert!(
        stdout.contains("nested sandbox-unavailable")
            && stdout.contains("already runs inside another sandbox"),
        "{stdout}"
    );
}

#[test]
fn no_guest_state_outlives_its_call_in_the_resident_helper() {
    skip_inside_a_sandbox!();
    let host = host();
    let leaky = package(
        r#"import * as dupin from 'dupin';
           export function search() {
             const seen = [
               typeof globalThis.left,
               typeof Array.prototype.left,
               typeof Object.getPrototypeOf(dupin.storage).left,
               String(Math.random === globalThis.realRandom),
             ];
             globalThis.left = 1;
             Array.prototype.left = 1;
             Object.getPrototypeOf(dupin.storage).left = 1;
             globalThis.realRandom = Math.random;
             return [{ title: seen.join(' ') }];
           }"#,
    );
    let mut pids = Vec::new();
    for _ in 0..3 {
        assert_eq!(
            titles(&search(&host, &leaky, "", Duration::from_secs(5)).unwrap()),
            ["undefined undefined undefined false"]
        );
        pids.push(host.helper_pid(&leaky).unwrap());
    }
    assert!(pids.iter().all(|pid| *pid == pids[0]), "{pids:?}");
}

const FORGETFUL_ENV: &str = "DUPIN_EXTENSION_HOST_FORGETFUL";

/// Not a test: a helper that holds no package, so it answers `missing` to every run that names
/// one without carrying its bytecode. Its rows count those runs.
#[test]
fn forgetful_helper_entry() {
    use std::os::fd::FromRawFd;
    use std::os::unix::net::UnixStream;

    use wire::{Answer, FromHelper, ToHelper};

    if std::env::var_os(FORGETFUL_ENV).is_none() {
        return;
    }
    // SAFETY: the host starts this process with the socket as standard input.
    let mut socket = unsafe { UnixStream::from_raw_fd(0) };
    let hello = FromHelper::Hello {
        version: wire::VERSION,
        engine: dupin_js_runtime::engine_version().into(),
    };
    wire::write(&mut socket, &hello, &[]).unwrap();
    let mut named_alone = 0;
    while let Ok(Some((message, _))) = wire::read::<ToHelper>(&mut socket) {
        let ToHelper::Run { id, modules, .. } = message else {
            continue;
        };
        let answer = match modules {
            None => {
                named_alone += 1;
                Answer::Missing
            }
            Some(_) => Answer::Rows {
                items: vec![Row {
                    id: "1".into(),
                    title: format!("carried after {named_alone} named alone"),
                    subtitle: String::new(),
                    aliases: Vec::new(),
                    keywords: Vec::new(),
                    match_text: None,
                    time: None,
                    file: None,
                    icon: None,
                    image: None,
                    section: None,
                    detail: None,
                    actions: Vec::new(),
                    web_search: None,
                    accessories: Vec::new(),
                    answer: None,
                }],
            },
        };
        wire::write(
            &mut socket,
            &FromHelper::Done {
                id,
                answer,
                answered: Vec::new(),
            },
            &[],
        )
        .unwrap();
    }
    std::process::exit(0);
}

fn forgetful_host() -> Host {
    Host::new(Box::new(|| {
        let mut command = helper_command("tests::forgetful_helper_entry")?;
        command.env(FORGETFUL_ENV, "1");
        Ok(command)
    }))
}

#[test]
fn a_package_the_helper_no_longer_holds_is_sent_again() {
    skip_inside_a_sandbox!();
    let echo = package(ECHO);
    let host = forgetful_host();
    let mut pids = Vec::new();
    for named_alone in 0..3 {
        assert_eq!(
            titles(&search(&host, &echo, "", Duration::from_secs(5)).unwrap()),
            [format!("carried after {named_alone} named alone")]
        );
        pids.push(host.helper_pid(&echo).unwrap());
    }
    assert!(pids.iter().all(|pid| *pid == pids[0]), "{pids:?}");
}

#[test]
fn packages_run_in_turn_past_what_the_helper_holds_are_never_named_alone() {
    skip_inside_a_sandbox!();
    // Three packages of 3 MiB of bytecode each, more than the helper holds together.
    let packages = Vec::from_fn(3, |n| {
        package(&format!(
            "const filler = '{n}{}'; export function search() {{ return [{{ title: filler }}]; }}",
            "x".repeat(3 * 1024 * 1024)
        ))
    });
    let host = forgetful_host();
    for package in packages.iter().cycle().take(9) {
        assert_eq!(
            titles(&search(&host, package, "", Duration::from_secs(5)).unwrap()),
            ["carried after 0 named alone"]
        );
    }
}

mod services;
mod views;
