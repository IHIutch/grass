use std::io::Write;

#[macro_use]
mod macros;

test!(
    module_functions_builtin,
    "@use 'sass:meta';\na {\n  color: inspect(meta.module-functions(meta));\n}\n",
    "a {\n  color: (\"feature-exists\": get-function(\"feature-exists\"), \"inspect\": get-function(\"inspect\"), \"type-of\": get-function(\"type-of\"), \"keywords\": get-function(\"keywords\"), \"calc-name\": get-function(\"calc-name\"), \"calc-args\": get-function(\"calc-args\"), \"accepts-content\": get-function(\"accepts-content\"), \"global-variable-exists\": get-function(\"global-variable-exists\"), \"variable-exists\": get-function(\"variable-exists\"), \"function-exists\": get-function(\"function-exists\"), \"mixin-exists\": get-function(\"mixin-exists\"), \"content-exists\": get-function(\"content-exists\"), \"module-variables\": get-function(\"module-variables\"), \"module-functions\": get-function(\"module-functions\"), \"module-mixins\": get-function(\"module-mixins\"), \"get-function\": get-function(\"get-function\"), \"get-mixin\": get-function(\"get-mixin\"), \"call\": get-function(\"call\"));\n}\n"
);
test!(
    module_variables_builtin,
    "@use 'sass:meta';\n@use 'sass:math';\na {\n  color: inspect(map-get(meta.module-variables(math), 'e'));\n}\n",
    "a {\n  color: 2.7182818285;\n}\n"
);
test!(
    global_var_exists_module,
    "@use 'sass:math';\na {\n  color: global-variable-exists(pi, $module: math);\n}\n",
    "a {\n  color: true;\n}\n"
);
test!(
    fn_exists_builtin,
    "@use 'sass:math';\na {\n  color: function-exists(acos, $module: math);\n}\n",
    "a {\n  color: true;\n}\n"
);
error!(
    fn_exists_module_dne,
    "a {\n  color: function-exists(c, d);\n}\n",
    "Error: There is no module with the namespace \"d\"."
);

#[test]
fn mixin_exists_module() {
    let input = "@use \"mixin_exists_module\" as module;\na {\n color: mixin-exists(foo, $module: module);\n}";
    tempfile!("mixin_exists_module.scss", "@mixin foo {}");
    assert_eq!(
        "a {\n  color: true;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn load_css_simple() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(load_css_simple);\n}";
    tempfile!("load_css_simple.scss", "a { color: red; }");
    assert_eq!(
        "a a {\n  color: red;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn load_css_explicit_args() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css($url: load_css_explicit_args, $with: null);\n}";
    tempfile!("load_css_explicit_args.scss", "a { color: red; }");
    assert_eq!(
        "a a {\n  color: red;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn load_css_non_string_url() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(2);\n}";
    tempfile!("load_css_non_string_url.scss", "a { color: red; }");
    assert_err!("Error: $url: 2 is not a string.", input);
}

#[test]
fn load_css_non_map_with() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(foo, 2);\n}";
    assert_err!("Error: $with: 2 is not a map.", input);
}

#[test]
fn load_css_with_single_variable() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(load_css_with_single_variable, $with: (\"a\": configured));\n}";
    tempfile!(
        "load_css_with_single_variable.scss",
        "$a: default !default;\nb { color: $a; }"
    );
    assert_eq!(
        "a b {\n  color: configured;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn load_css_with_multiple_variables() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(load_css_with_multiple_variables, $with: (\"x\": 1, \"y\": 2));\n}";
    tempfile!(
        "load_css_with_multiple_variables.scss",
        "$x: default !default;\n$y: default !default;\nb { color: $x $y; }"
    );
    assert_eq!(
        "a b {\n  color: 1 2;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn load_css_with_null_value() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(load_css_with_null_value, $with: (\"a\": null));\n}";
    tempfile!(
        "load_css_with_null_value.scss",
        "$a: default !default;\nb { color: $a; }"
    );
    assert_eq!(
        "a b {\n  color: default;\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn load_css_with_unconfigured_variable() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(load_css_with_unconfigured_variable, $with: (\"b\": value));\n}";
    tempfile!(
        "load_css_with_unconfigured_variable.scss",
        "$a: default !default;\nb { color: $a; }"
    );
    assert_err!(
        "Error: $b was not declared with !default in the @used module.",
        input
    );
}

#[test]
fn load_css_with_builtin_module() {
    let input = "@use \"sass:meta\";\na {\n @include meta.load-css(\"sass:color\", $with: (\"a\": value));\n}";
    assert_err!(
        "Error: Built-in module sass:color can't be configured.",
        input
    );
}

// Module members are enumerated in declaration order, like dart-sass's
// `LinkedHashMap`-backed member maps. The order must not depend on when an
// identifier was first interned: below, `$n` is interned while evaluating an
// unrelated module (`list.nth`'s `$n` parameter) and `$zz-other`/`$zebra` are
// declared by earlier modules. Expectations from `npx sass@1.101.0`.
#[test]
fn module_variables_order_independent_of_interning() {
    let input = "@use \"sass:meta\";\n@use \"member-order-warm\";\n@use \"member-order-earlier\";\n@use \"member-order-subject\";\na {\n  members: meta.inspect(meta.module-variables(\"member-order-subject\"));\n}\n";
    tempfile!(
        "_member-order-warm.scss",
        "@use \"sass:list\";\n$ignore: list.nth((1, 2), 1);\n"
    );
    tempfile!("_member-order-earlier.scss", "$zz-other: 0;\n");
    tempfile!("_member-order-subject.scss", "$n: 2;\n$zz-other: 1;\n");
    assert_eq!(
        "a {\n  members: (\"n\": 2, \"zz-other\": 1);\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn module_members_declaration_order() {
    let input = "@use \"sass:map\";\n@use \"sass:meta\";\n@use \"member-order-pre\";\n@use \"member-order-decl\";\na {\n  vars: meta.inspect(meta.module-variables(\"member-order-decl\"));\n  fns: meta.inspect(map.keys(meta.module-functions(\"member-order-decl\")));\n  mixins: meta.inspect(map.keys(meta.module-mixins(\"member-order-decl\")));\n}\n";
    tempfile!("_member-order-pre.scss", "$zebra: 0;\n$apple: 0;\n");
    tempfile!(
        "_member-order-decl.scss",
        "$apple: 1;\n$zebra: 2;\n$apple: 3;\n@mixin zm {}\n@mixin am {}\n@function zf() {@return 1}\n@function af() {@return 1}\n"
    );
    assert_eq!(
        "a {\n  vars: (\"apple\": 3, \"zebra\": 2);\n  fns: \"zf\", \"af\";\n  mixins: \"zm\", \"am\";\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

#[test]
fn module_variables_global_declared_in_mixin_keeps_assignment_order() {
    let input = "@use \"sass:meta\";\n@use \"member-order-global\";\na {\n  vars: meta.inspect(meta.module-variables(\"member-order-global\"));\n}\n";
    tempfile!(
        "_member-order-global.scss",
        "$x: 1;\n@mixin m { $late: 1 !global; }\n$a: 2;\n@include m;\n$y: 3;\n"
    );
    assert_eq!(
        "a {\n  vars: (\"x\": 1, \"a\": 2, \"late\": 1, \"y\": 3);\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

// Forwarded members come first, in `@forward` order, then local members; a
// `show` clause orders by the clause, and a shadowed name keeps the position
// where it first appeared.
#[test]
fn module_variables_forwarded_order() {
    let input = "@use \"sass:meta\";\n@use \"member-order-pre2\";\n@use \"member-order-show\";\n@use \"member-order-hide\";\n@use \"member-order-prefix\";\n@use \"member-order-shadow\";\na {\n  show: meta.inspect(meta.module-variables(\"member-order-show\"));\n  hide: meta.inspect(meta.module-variables(\"member-order-hide\"));\n  prefix: meta.inspect(meta.module-variables(\"member-order-prefix\"));\n  shadow: meta.inspect(meta.module-variables(\"member-order-shadow\"));\n}\n";
    tempfile!("_member-order-pre2.scss", "$zebra: 0;\n$apple: 0;\n");
    tempfile!(
        "_member-order-lib.scss",
        "$zebra: 1;\n$mango: 2;\n$apple: 3;\n"
    );
    tempfile!("_member-order-lib2.scss", "$q: 1;\n$b: 2;\n");
    tempfile!(
        "_member-order-show.scss",
        "@forward \"member-order-lib\" show $apple, $zebra;\n@forward \"member-order-lib2\";\n$local-z: 1;\n$local-a: 2;\n"
    );
    tempfile!(
        "_member-order-hide.scss",
        "@forward \"member-order-lib\" hide $mango;\n$local: 1;\n"
    );
    tempfile!(
        "_member-order-prefix.scss",
        "@forward \"member-order-lib\" as p-*;\n"
    );
    tempfile!(
        "_member-order-shadow.scss",
        "@forward \"member-order-lib2\";\n@forward \"member-order-lib\";\n$b: 9;\n"
    );
    assert_eq!(
        "a {\n  show: (\"apple\": 3, \"zebra\": 1, \"q\": 1, \"b\": 2, \"local-z\": 1, \"local-a\": 2);\n  hide: (\"zebra\": 1, \"apple\": 3, \"local\": 1);\n  prefix: (\"p-zebra\": 1, \"p-mango\": 2, \"p-apple\": 3);\n  shadow: (\"q\": 1, \"b\": 9, \"zebra\": 1, \"mango\": 2, \"apple\": 3);\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

// `!global` declarations in unreachable branches still create module members,
// in the order the declarations appear. Expectation from `npx sass@1.101.0`.
#[test]
fn module_variables_unreachable_globals_keep_source_order() {
    let input = "@use \"sass:meta\";\n@use \"member-order-facade\";\na {\n  members: meta.inspect(meta.module-variables(\"member-order-facade\"));\n}\n";
    tempfile!(
        "_member-order-facade.scss",
        "$live: 1;\n$last: 2;\n@if false {\n  $zebra: 0 !global;\n  $apple: 0 !global;\n  $moon: 0 !global;\n  $fruit: 0 !global;\n}\n"
    );
    assert_eq!(
        "a {\n  members: (\"live\": 1, \"last\": 2, \"zebra\": null, \"apple\": null, \"moon\": null, \"fruit\": null);\n}\n",
        &grass::from_string(input.to_string(), &grass::Options::default()).expect(input)
    );
}

// sass:color's member set differs from dart-sass's, but the functions both
// expose follow dart-sass's relative order. Expectation from
// `npx sass@1.101.0`.
test!(
    module_functions_color_shared_order,
    "@use \"sass:color\" as member-order-color;\n@use \"sass:list\";\n@use \"sass:map\";\n@use \"sass:meta\";\n$names: map.keys(meta.module-functions(\"member-order-color\"));\n@function before($a, $b) {\n  @return list.index($names, $a) < list.index($names, $b);\n}\na {\n  red-adjust: before(\"red\", \"adjust\");\n  mix-channel: before(\"mix\", \"channel\");\n  hwb-alpha: before(\"hwb\", \"alpha\");\n  space-complement: before(\"space\", \"complement\");\n  ie-hex-str-change: before(\"ie-hex-str\", \"change\");\n}\n",
    "a {\n  red-adjust: true;\n  mix-channel: true;\n  hwb-alpha: true;\n  space-complement: true;\n  ie-hex-str-change: false;\n}\n"
);
