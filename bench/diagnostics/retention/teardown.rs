// Build as a grass_compiler example in a disposable tree with teardown.patch.
use grass_compiler::{from_string_with_url_and_source_map, Options, Visitor};
use std::{env, fs, time::Instant};

fn main() {
    let mut args = env::args().skip(1);
    let project = args.next().expect("project");
    let entry = args.next().expect("SCSS entry");
    let options = Options::default()
        .quiet(true)
        .load_paths(&args.collect::<Vec<_>>());
    let source = fs::read_to_string(&entry).unwrap();
    let expected = grass_compiler::from_path(&entry, &options).unwrap();
    Visitor::take_teardown();
    assert!(!expected.is_empty());

    for round in 1..=13 {
        // Keep the error and recovery adjacent. Alternate which success runs first.
        let mut cases = ["stable", "unique", "error", "recovery"];
        if round % 2 == 0 {
            cases.swap(0, 1);
        }
        for case in cases {
            let id = match case {
                "unique" => round,
                "error" => round + 100,
                _ => 0,
            };
            let tail = if case == "error" {
                "@error probe-failure;"
            } else {
                ""
            };
            let input = format!("{source}\n$probe-{id:05}: 1; {tail}");
            let start = Instant::now();
            let result = from_string_with_url_and_source_map(input, &entry, &options);
            let total = start.elapsed();
            let teardown = Visitor::take_teardown();
            if case == "error" {
                assert!(
                    matches!(result.unwrap_err().kind(), grass_compiler::ErrorKind::ParseError {message, ..} if message == "probe-failure")
                );
            } else {
                assert_eq!(result.unwrap().0, expected);
            }
            if round > 3 {
                println!(
                    "{project},{round},{case},{},{}",
                    total.as_nanos(),
                    teardown.as_nanos()
                );
            }
        }
    }
}
