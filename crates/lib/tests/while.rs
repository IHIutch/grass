use macros::TestFs;

#[macro_use]
mod macros;

test!(
    inner_increment_var,
    "$a: 4;\n$b: 1;\na {\n  @while $a > $b {\n    color: $b;\n    $b: $b + 1;\n  }\n}",
    "a {\n  color: 1;\n  color: 2;\n  color: 3;\n}\n"
);
test!(
    outer_increment_var,
    "$a: 4;\n$b: 1;\n@while $a > $b {\na {\n    color: $b;\n  }\n  $b: $b + 1;\n}",
    "a {\n  color: 1;\n}\n\na {\n  color: 2;\n}\n\na {\n  color: 3;\n}\n"
);
test!(
    inner_while_false,
    "a {\n  @while false {\n    color: foo;\n  }\n}",
    ""
);
test!(
    outer_while_false,
    "@while false {\na {\n    color: $b;\n  }\n  $b: $b + 1;\n}",
    ""
);
error!(
    while_empty_condition,
    "@while {}", "Error: Expected expression."
);
test!(
    early_return_in_function,
    "@function bar() {\n  @while (true) {\n    @return true;\n  }\n}\n\na {\n  color: bar();\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    nested_while_at_root_scope,
    "$continue_inner: true;\n$continue_outer: true;\n\n@while $continue_outer {\n  @while $continue_inner {\n    $continue_inner: false;\n  }\n\n  $continue_outer: false;\n}\n\nresult {\n  continue_outer: $continue_outer;\n  continue_inner: $continue_inner;\n}\n",
    "result {\n  continue_outer: false;\n  continue_inner: false;\n}\n"
);
test!(
    nested_while_not_at_root_scope,
    "$continue_inner: true;
     $continue_outer: true;

     result {
       @while $continue_outer {
         @while $continue_inner {
           $continue_inner: false;
         }

         $continue_outer: false;
       }

       continue_outer: $continue_outer;
       continue_inner: $continue_inner;
     }",
    "result {\n  continue_outer: true;\n  continue_inner: true;\n}\n"
);
test!(
    local_scope_at_root,
    "$continue_inner: true;
    $continue_outer: true;

    @while $continue_outer {
      $local_implicit: outer;
      $local_explicit: outer !global;
      $local_default: outer !default;

      @while $continue_inner {
        $local_implicit: inner;
        $local_explicit: inner !global;
        $local_default: inner !default;
        $continue_inner: false;
      }

      $continue_outer: false;
    }

    result {
      @if variable-exists(local_default) {
        local_default: $local_default;
      }

      @if variable-exists(local_implicit) {
        local_implicit: $local_implicit;
      }

      @if variable-exists(local_explicit) {
        local_explicit: $local_explicit;
      }
    }",
    "result {\n  local_explicit: inner;\n}\n"
);
test!(
    global_scope_at_root,
    "$continue_inner: true;
    $continue_outer: true;
    $root_default: initial;
    $root_implicit: initial;
    $root_explicit: initial !global;

    @while $continue_outer {
    $root_implicit: outer;
    $root_explicit: outer !global;
    $root_default: outer !default;

    @while $continue_inner {
        $root_implicit: inner;
        $root_explicit: inner !global;
        $root_default: inner !default;
        $continue_inner: false;
    }

    $continue_outer: false;
    }

    result {
    root_default: $root_default;
    root_implicit: $root_implicit;
    root_explicit: $root_explicit;
    }",
    "result {\n  root_default: initial;\n  root_implicit: inner;\n  root_explicit: inner;\n}\n"
);
test!(
    if_inside_while,
    "$continue_outer: true;
    @while $continue_outer {
      a {
        color: red;
      }

      @if true {
        $continue_outer: false;
      }

      a {
        color: blue;
      }
    }",
    "a {\n  color: red;\n}\n\na {\n  color: blue;\n}\n"
);
test!(
    multiline_comments_everywhere,
    "  /**/  @while  /**/  false  /**/  {}  /**/  ",
    "/**/ /**/\n"
);
error!(
    missing_closing_curly_brace,
    "@while false {", "Error: expected \"}\"."
);

// The rest of this file covers loops that only compute with numbers, some of
// which run without the interpreter (see `evaluate/numeric_loop.rs`), and loops
// that differ from those in one way. The expected CSS is that of dart-sass
// 1.101.0.
//
// note: unlike dart-sass, grass doesn't treat numbers that differ by less than
// 1e-11 as equal in `<`, `<=`, `>` and `>=`, in a loop or anywhere else. No
// condition here compares such numbers.

test!(
    while_false_at_first_changes_nothing,
    r#"a {
       $i: 5px;
       $unset: null;
       @while $i < 5px {
         $i: $i + 1px;
         $unset: 1;
         $new: $i;
       }
       i: $i;
       unset: inspect($unset);
       new: variable-exists(new);
     }"#,
    "a {\n  i: 5px;\n  unset: null;\n  new: false;\n}\n"
);
test!(
    nested_while_long_division,
    r#"@function divide($dividend, $divisor, $precision: 10) {
       $sign: if(sass($dividend > 0 and $divisor > 0): 1; else: -1);
       $remainder: abs($dividend);
       $divisor: abs($divisor);
       $result: 0;
       $factor: 10;
       @while ($remainder > 0 and $precision >= 0) {
         $quotient: 0;
         @while ($remainder >= $divisor) {
           $remainder: $remainder - $divisor;
           $quotient: $quotient + 1;
         }
         $result: $result * 10 + $quotient;
         $factor: $factor * .1;
         $remainder: $remainder * 10;
         $precision: $precision - 1;
         @if ($precision < 0 and $remainder >= $divisor * 5) {
           $result: $result + 1;
         }
       }
       @return $result * $factor * $sign;
     }
     a {
       a: divide(1, 3);
       b: divide(2, 3);
       c: divide(-22, 7);
       d: divide(1.5, 12);
       e: divide(1000000, 7, 3);
       f: divide(0, 7);
     }"#,
    "a {\n  a: 0.3333333333;\n  b: 0.6666666667;\n  c: -3.1428571429;\n  d: 0.125;\n  e: 142857.143;\n  f: 0;\n}\n"
);
test!(
    variable_first_assigned_in_while_ends_with_it,
    r#"$q: global;
     a {
       $i: 0;
       $sum: 0;
       @while $i < 3 {
         $q: $i * 2;
         $r: $q + 1;
         $sum: $sum + $r;
         $i: $i + 1;
       }
       sum: $sum;
       i: $i;
       q: $q;
       r: variable-exists(r);
     }
     b {
       $i: 0;
       $sum: 0;
       @while $i < 3 {
         $r: $i + 1;
         $sum: $sum + $r;
         $i: $i + 1;
       }
       sum: $sum;
       r: variable-exists(r);
     }"#,
    "a {\n  sum: 9;\n  i: 3;\n  q: global;\n  r: false;\n}\n\nb {\n  sum: 6;\n  r: false;\n}\n"
);
test!(
    while_keeps_its_variables_between_iterations,
    r#"a {
       $i: 0;
       $sum: 0;
       @while $i < 4 {
         @if $i > 0 {
           $sum: $sum + $previous;
         }
         $previous: $i * 10;
         $i: $i + 1;
       }
       sum: $sum;
     }"#,
    "a {\n  sum: 30;\n}\n"
);
test!(
    variable_first_assigned_in_if_ends_with_it,
    r#"a {
       $i: 0;
       @while $i < 2 {
         @if $i >= 0 {
           $inner: $i;
         }
         exists: variable-exists(inner);
         $i: $i + 1;
       }
     }
     b {
       $i: 0;
       $seen: 0;
       @while $i < 2 {
         @if $i >= 0 {
           $inner: $i;
           $seen: $seen + $inner;
         }
         $i: $i + 1;
       }
       seen: $seen;
       exists: variable-exists(inner);
     }"#,
    "a {\n  exists: false;\n  exists: false;\n}\n\nb {\n  seen: 1;\n  exists: false;\n}\n"
);
test!(
    while_changes_variable_of_outer_block,
    r#"a {
       $i: 0;
       $outer: 1;
       b {
         $inner: 0;
         @while $i < 3 {
           $i: $i + 1;
           $outer: $outer * 2;
           $inner: $inner + $outer;
         }
         inner: $inner;
       }
       i: $i;
       outer: $outer;
     }"#,
    "a b {\n  inner: 14;\n}\na {\n  i: 3;\n  outer: 8;\n}\n"
);
test!(
    while_in_if_changes_function_variable,
    r#"@function f($n) {
       $sum: 0;
       @if $n > 0 {
         $i: 0;
         @while $i < $n {
           $sum: $sum + $i;
           $i: $i + 1;
         }
       }
       @return $sum;
     }
     a {
       b: f(5) f(0) f(3);
     }"#,
    "a {\n  b: 10 0 3;\n}\n"
);
test!(
    while_in_root_if_changes_globals,
    r#"$sum: 0;
     $i: 0;
     @if true {
       @while $i < 3 {
         $i: $i + 1;
         $sum: $sum + $i;
         $new: $i;
       }
     }
     @if true {
       $local: 0;
       @while $local < 3 {
         $local: $local + 1;
         $sum: $local;
       }
     }
     a {
       i: $i;
       sum: $sum;
       new: variable-exists(new);
     }"#,
    "a {\n  i: 3;\n  sum: 3;\n  new: false;\n}\n"
);
test!(
    while_reads_changed_global,
    r#"$step: 1;
     @function steps($to) {
       $i: 0;
       $n: 0;
       @while $i < $to {
         $i: $i + $step;
         $n: $n + 1;
       }
       @return $n;
     }
     a {
       a: steps(12) steps(12);
       $step: 4 !global;
       b: steps(12) steps(12);
       $step: 5 !global;
       c: steps(12) steps(12);
     }"#,
    "a {\n  a: 12 12;\n  b: 3 3;\n  c: 3 3;\n}\n"
);
test!(
    while_variable_seen_by_mixin,
    r#"a {
       $i: 0;
       @mixin show { i: $i; }
       @include show;
       @while $i < 3 {
         $i: $i + 1;
       }
       @include show;
     }"#,
    "a {\n  i: 0;\n  i: 3;\n}\n"
);
test!(
    global_flag_in_while,
    r#"$total: 1;
     @function count() {
       $i: 0;
       $total: 100;
       @while $i < 3 {
         $total: $i !global;
         $i: $i + 1;
       }
       @return $total;
     }
     a {
       local: count();
       global: $total;
     }"#,
    "a {\n  local: 100;\n  global: 2;\n}\n"
);
test!(
    default_flag_in_while,
    r#"a {
       $i: 0;
       $set: 7;
       $empty: null;
       @while $i < 3 {
         $set: $i !default;
         $empty: $i !default;
         $i: $i + 1;
       }
       set: $set;
       empty: $empty;
     }"#,
    "a {\n  set: 7;\n  empty: 0;\n}\n"
);
test!(
    while_changes_unit_from_none_to_px,
    r#"a {
       $x: 1;
       $i: 0;
       @while $i < 3 {
         $x: $x + 1px;
         $i: $i + 1;
         x: $x;
       }
     }
     b {
       $x: 1;
       $i: 0;
       @while $i < 3 {
         $x: $x + 1px;
         $i: $i + 1;
       }
       x: $x;
     }
     c {
       $x: 1;
       $i: 3;
       @while $i < 3 {
         $x: $x + 1px;
         $i: $i + 1;
       }
       x: $x;
     }"#,
    "a {\n  x: 2px;\n  x: 3px;\n  x: 4px;\n}\n\nb {\n  x: 4px;\n}\n\nc {\n  x: 1;\n}\n"
);
test!(
    while_with_units,
    r#"a {
       $x: 1px;
       $y: 2em;
       @while $x < 10 {
         $x: $x * 2 + 1;
         $y: $y - 0.5em;
       }
       x: $x;
       y: $y;
     }
     b {
       $x: 1px;
       $n: 0;
       @while $x < 1in {
         $x: $x + 1cm;
         $n: $n + 1;
       }
       x: $x;
       n: $n;
     }"#,
    "a {\n  x: 15px;\n  y: 0.5em;\n}\n\nb {\n  x: 114.3858267717px;\n  n: 3;\n}\n"
);
test!(
    while_never_evaluates_incompatible_units,
    r#"a {
       $x: 1px;
       $i: 0;
       @while $i < 5 {
         $i: $i + 1;
         @if $i > 9 {
           $x: $x + 1s;
         }
       }
       x: $x;
       i: $i;
     }"#,
    "a {\n  x: 1px;\n  i: 5;\n}\n"
);
// note: dart-sass has error "Error: 1px and 5s have incompatible units."
error!(
    while_compares_incompatible_units,
    r#"a {
       $x: 1px;
       @while $x < 5s {
         $x: $x + 1px;
       }
       x: $x;
     }"#,
    "Error: Incompatible units s and px."
);
// note: dart-sass has error "Error: 1px and 1s have incompatible units."
error!(
    while_compares_incompatible_units_later,
    r#"a {
       $x: 1px;
       $i: 0;
       @while $i < 5 {
         $i: $i + 1;
         @if $i > 3 {
           $x: $x + 1s;
         }
       }
       x: $x;
     }"#,
    "Error: Incompatible units s and px."
);
test!(
    while_with_nan_and_infinity,
    r#"@use "sass:math";
     @function run($x, $step) {
       $n: 0;
       @while $x <= 10 and $n < 5 {
         $x: $x + $step;
         $n: $n + 1;
       }
       $m: 0;
       @while $x > 10 and $m < 5 {
         $x: $x - $step;
         $m: $m + 1;
       }
       @return $x $n $m;
     }
     $nan: math.div(0, 0);
     $infinity: math.div(1, 0);
     a {
       nan: run($nan, 1);
       nan-step: run(1, $nan);
       infinity: run($infinity, 1);
       minus-infinity: run(-$infinity, 1);
       infinite-step: run(1, $infinity);
     }
     b {
       $x: 1e300;
       $i: 0;
       @while $i < 3 {
         $x: $x * 1e300;
         $i: $i + 1;
       }
       x: $x;
       $x: $x * 0;
       $i: 0;
       @while $x >= 0 or $i < 2 {
         $i: $i + 1;
       }
       i: $i;
     }"#,
    "a {\n  nan: calc(NaN) 0 0;\n  nan-step: calc(NaN) 1 0;\n  infinity: calc(infinity) 0 5;\n  minus-infinity: calc(-infinity) 5 0;\n  infinite-step: calc(NaN) 1 1;\n}\n\nb {\n  x: calc(infinity);\n  i: 2;\n}\n"
);
test!(
    while_with_negative_zero,
    r#"@use "sass:math";
     a {
       $x: 5;
       $zero: 1;
       $i: 0;
       @while $i < 1 {
         $x: $x * 0;
         $zero: $x * -1;
         $sum: $zero + 0;
         $i: $i + 1;
       }
       x: math.div(1, $x);
       zero: math.div(1, $zero);
     }
     b {
       $zero: 0 * -1;
       $i: 0;
       $n: 0;
       @while $zero >= 0 and $i < 3 {
         $zero: $zero - 0;
         $i: $i + 1;
         @if $zero < 0 {
           $n: $n + 1;
         }
       }
       zero: math.div(1, $zero);
       i: $i;
       n: $n;
     }"#,
    "a {\n  x: calc(infinity);\n  zero: calc(-infinity);\n}\n\nb {\n  zero: calc(-infinity);\n  i: 3;\n  n: 0;\n}\n"
);
test!(
    while_reaches_rounding_boundary,
    r#"@function repeat($x, $times, $add, $multiply: 1) {
       @while $times > 0 {
         $x: $x * $multiply + $add;
         $times: $times - 1;
       }
       // Show the digits that rounding hides too.
       @return $x ($x - 1) * 1e16 $x * 1e11;
     }
     a {
       tenths: repeat(0, 10, 0.1);
       below: repeat(0, 4, 0.00000000001);
       half: repeat(0, 5, 0.00000000001);
       above: repeat(0, 6, 0.00000000001);
       power: repeat(1, 10, 0, 0.1);
       thirds: repeat(0.3333333333, 3, 0.00000000003);
       large: repeat(1, 45, 1, 2);
       small: repeat(1, 300, 0, 0.1);
     }"#,
    "a {\n  tenths: 1 -1.1102230246 99999999999.99998;\n  below: 0 -9999999999600000 4;\n  half: 0 -9999999999500000 5;\n  above: 0.0000000001 -9999999999400000 6;\n  power: 0.0000000001 -9999999999000000 10;\n  thirds: 0.3333333334 -6666666666100001 33333333339;\n  large: 70368744177663 703687441776620000000000000000 7036874417766300000000000;\n  small: 0 -10000000000000000 0;\n}\n"
);
test!(
    return_in_while,
    r#"@function first-over($limit) {
       $i: 1;
       @while $i < 100 {
         @if $i > $limit {
           @return $i;
         }
         $i: $i * 2;
       }
       @return none;
     }
     a {
       a: first-over(5);
       b: first-over(31);
       c: first-over(1000);
     }"#,
    "a {\n  a: 8;\n  b: 32;\n  c: none;\n}\n"
);
test!(
    warn_in_while,
    r#"a {
       $i: 0;
       @while $i < 3 {
         $i: $i + 1;
         @warn "at #{$i}";
       }
       i: $i;
     }"#,
    "a {\n  i: 3;\n}\n"
);
error!(
    error_in_while,
    r#"a {
       $i: 0;
       @while $i < 3 {
         $i: $i + 1;
         @if $i > 1 {
           @error "stopped at #{$i}";
         }
       }
     }"#,
    r#"Error: "stopped at 2""#
);
test!(
    while_with_other_operators,
    r#"a {
       $i: 0;
       $n: 0;
       $big: 0;
       @while not ($i == 6) and $i != 7 {
         @if $i % 2 == 0 or $i > 4 {
           $n: $n + 1;
         } @else {
           $big: $big + 10;
         }
         $i: $i + 1;
       }
       n: $n;
       big: $big;
     }"#,
    "a {\n  n: 4;\n  big: 20;\n}\n"
);
test!(
    while_with_comments_and_numbers_from_other_types,
    r#"@function f($n, $list) {
       $length: length($list);
       $text: a;
       // One comment
       @while $n > $length {
         /* Another */
         // And another
         $n: $n - 1;
       }
       @while $n > 0 {
         $text: $text + $n;
         $n: $n - 1;
       }
       @return $text;
     }
     a {
       b: f(6, 1 2 3);
     }"#,
    "a {\n  b: a321;\n}\n"
);
test!(
    while_over_100_000_iterations,
    r#"@function count($to) {
       $i: 0;
       $sum: 0;
       @while $i < $to {
         $last: $i;
         $i: $i + 1;
         $sum: $sum + $last;
       }
       @return $i $sum;
     }
     a {
       below: count(99999);
       at: count(100000);
       above: count(100001);
     }"#,
    "a {\n  below: 99999 4999850001;\n  at: 100000 4999950000;\n  above: 100001 5000050000;\n}\n"
);

/// Each variable points at the expression it was last assigned, or at the one
/// it was copied from at the time.
#[test]
fn while_source_map_points_at_last_assignments() {
    let input = "a {
  $first: 1;
  $copy: 1;
  $kept: 1;
  $chain: 1;
  $i: 0;
  @while $i < 3 {
    $chain: $copy;
    $copy: $first;
    $first: $first * 2;
    @if $i > 5 {
      $kept: 2;
    }
    $i: $i + 1;
  }
  first: $first;
  copy: $copy;
  chain: $chain;
  kept: $kept;
  i: $i;
}
";
    let options = grass::Options::default().source_map(true);
    let (css, map) = grass::from_string_with_source_map(input, &options).unwrap();
    assert_eq!(
        css,
        "a {\n  first: 8;\n  copy: 4;\n  chain: 2;\n  kept: 1;\n  i: 3;\n}\n"
    );
    let map = map.unwrap().to_json(None, false);
    let mappings = "AAAA;EAeE,OANU;EAOV,MAPU;EAQV,OARU;EASV,MAfO;EAgBP,GANM";
    assert!(
        map.contains(&format!("\"mappings\":\"{mappings}\"")),
        "{map}"
    );
}

#[test]
fn while_assigns_variable_of_nested_import() {
    let mut fs = TestFs::new();
    fs.add_file(
        "_library.scss",
        "$count: 0; @function count() { @return $count; }",
    );
    fs.add_file("_forwards.scss", "@forward \"library\";");
    let input = "a {
        @import \"forwards\";
        $i: 0;
        @while $i < 3 {
            $i: $i + 1;
            $count: $i * 2;
        }
        count: $count count();
    }";
    let options = grass::Options::default().quiet(true).fs(&fs);
    let css = grass::from_string(input, &options).unwrap();
    assert_eq!(css, "a {\n  count: 6 6;\n}\n");
}

/// Where `$x` was found before the loop is not where it is afterwards.
#[test]
fn while_finds_variables_declared_since_they_were_last_read() {
    let mut fs = TestFs::new();
    fs.add_file("_part.scss", "@use \"sass:math\"; $x: 2;");
    for source_map in [false, true] {
        let options = grass::Options::default()
            .quiet(true)
            .fs(&fs)
            .source_map(source_map);
        for input in [
            "$x: 1; a { y: $x; @import \"part\"; @while 1 > 2 { $t: 1; } z: $x; }",
            "$x: 1; a { $i: 0; y: $x; @import \"part\"; @while $x < 2 { $x: $x + 1; } z: $x; }",
            "$x: 1; a { y: $x; @import \"part\"; @while 1 > 2 { $t: 1; @debug a; } z: $x; }",
            "$x: 1; a { y: $x; @mixin m { @while 1 > 2 { $t: 1; } z: $x; } $x: 2; @include m; }",
        ] {
            let css = grass::from_string(input, &options).unwrap();
            assert_eq!(css, "a {\n  y: 1;\n  z: 2;\n}\n", "{input}");
        }
    }
}
