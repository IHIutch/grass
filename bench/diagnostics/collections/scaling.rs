//! Build with the command in README.md. Use the system allocator throughout.
use std::time::Instant;

fn main() {
    println!("operation,size,median_us");
    for (op, sizes, update, read) in [
        (
            "append",
            [500, 1000, 2000, 4000],
            "list.append($x, $i)",
            "list.length($x)",
        ),
        (
            "set",
            [200, 400, 800, 1600],
            "map.set($x, $i, $i)",
            "map.get($x, $n)",
        ),
        (
            "overwrite",
            [4, 8, 32, 128],
            "map.merge($x, (1: $i))",
            "map.get($x, 1)",
        ),
    ] {
        for size in sizes {
            let (init, n) = if op == "overwrite" {
                let entries = (1..=size)
                    .map(|key| format!("{key}: 0"))
                    .collect::<Vec<_>>()
                    .join(", ");
                (format!("({entries})"), 1000)
            } else {
                ("()".to_owned(), size)
            };
            let source = format!(
                r#"@use "sass:list"; @use "sass:map";
                $x: {init}; $n: {n};
                @for $i from 1 through $n {{ $x: {update}; }}
                a {{ result: {read}; }}"#
            );
            let expected = format!("a {{\n  result: {n};\n}}\n");
            let mut samples = Vec::new();
            for run in 0..7 {
                let start = Instant::now();
                let css = grass::from_string(source.as_str(), &grass::Options::default()).unwrap();
                let elapsed = start.elapsed();
                assert_eq!(css, expected);
                if run >= 2 {
                    samples.push(elapsed);
                }
            }
            samples.sort_unstable();
            println!("{op},{size},{}", samples[2].as_micros());
        }
    }
}
