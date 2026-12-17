#[macro_use]
mod macros;

test!(
    compresses_simple_rule,
    "a {\n  color: red;\n}\n",
    "a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    compresses_rule_with_many_styles,
    "a {\n  color: red;\n  color: green;\n  color: blue;\n}\n",
    "a{color:red;color:green;color:blue}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    compresses_media_rule,
    "@media foo {\n  a {\n    color: red;\n  }\n}\n",
    "@media foo{a{color:red}}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    compresses_selector_with_space_after_comma,
    "a, b {\n  color: red;\n}\n",
    "a,b{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    compresses_selector_with_newline_after_comma,
    "a,\nb {\n  color: red;\n}\n",
    "a,b{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    emits_bom_when_compressed,
    "a {\n  color: 👭;\n}\n",
    "\u{FEFF}a{color:👭}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_space_between_selector_combinator,
    "a > b {\n  color: red;\n}\n",
    "a>b{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_multiline_comment_before_style,
    "a {\n  /* abc */\n  color: red;\n}\n",
    "a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_multiline_comment_after_style,
    "a {\n  color: red;\n  /* abc */\n}\n",
    "a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_multiline_comment_between_styles,
    "a {\n  color: red;\n  /* abc */\n  color: green;\n}\n",
    "a{color:red;color:green}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_multiline_comment_before_ruleset,
    "/* abc */a {\n  color: red;\n}\n",
    "a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    keeps_preserved_multiline_comment_before_ruleset,
    "/*! abc */a {\n  color: red;\n}\n",
    "/*! abc */a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_multiline_comment_after_ruleset,
    "a {\n  color: red;\n}\n/* abc */",
    "a{color:red}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_multiline_comment_between_rulesets,
    "a {\n  color: red;\n}\n/* abc */b {\n  color: green;\n}\n",
    "a{color:red}b{color:green}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_spaces_in_comma_separated_list,
    "a {\n  color: a, b, c;\n}\n",
    "a{color:a,b,c}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_leading_zero_in_number_under_1,
    "a {\n  color: 0.5;\n}\n",
    "a{color:.5}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    removes_leading_zero_in_number_under_1_in_rgba_alpha_channel,
    "a {\n  color: rgba(1, 1, 1, 0.5);\n}\n",
    "a{color:rgba(1,1,1,.5)}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    retains_leading_zero_in_opacity,
    "a {\n  color: opacity(0.5);\n}\n",
    "a{color:opacity(0.5)}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    retains_leading_zero_in_saturate,
    "a {\n  color: saturate(0.5);\n}\n",
    "a{color:saturate(0.5)}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    retains_leading_zero_in_grayscale,
    "a {\n  color: grayscale(0.5);\n}\n",
    "a{color:grayscale(0.5)}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    retains_zero_without_decimal,
    "a {\n  color: 0.0;\n  color: 0;\n}\n",
    "a{color:0;color:0}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    color_can_be_three_hex,
    "a {\n  color: white;\n}\n",
    "a{color:#fff}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    color_cant_be_three_hex_but_hex_is_shorter,
    "a {\n  color: aquamarine;\n}\n",
    "a{color:#7fffd4}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    slash_list,
    "@use 'sass:list'; a {\n  color: list.slash(a, b, c);\n}\n",
    "a{color:a/b/c}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    retains_space_between_calc_operations,
    "a {\n  width: calc(100% + 32px);\n}\n",
    "a{width:calc(100% + 32px)}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    cyan_normalized_to_aqua,
    "a {\n  color: cyan;\n}\n",
    "a{color:aqua}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    compressed_keeps_same_line_loud_comments,
    "a { /*! x */\n  b: c; /*! y */\n  d {\n    e: f;\n  } /*! z */\n}\n",
    "a{/*! x */b:c;/*! y */}a d{e:f}a{/*! z */}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    interpolation_preserves_color_spelling_in_selectors,
    "$c: transparent; .a-#{$c} {b:c}",
    ".a-transparent{b:c}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    interpolation_normalizes_only_hex_colors_with_explicit_alpha,
    r##"@each $c in #f00f, #ff0000ff { .a-#{$c} {same: #{$c} == "red"} }
        a {x: #{#abcF}; y: #{#abc}; z: #{#AAbBcc}}"##,
    ".a-red{same:true}.a-red{same:true}a{x:#aabbcc;y:#abc;z:#AAbBcc}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    interpolation_uses_expanded_text_inside_compressed_declarations,
    "$c: transparent; .x {a: a-#{$c}; b: #{#ff0000}; c: $c; d: #{(.5, 2)}}",
    ".x{a:a-transparent;b:#ff0000;c:rgba(0,0,0,0);d:0.5, 2}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    interpolation_preserves_concatenated_color_names,
    r##"$key: transparent; $suffix: "-" + $key;
        .bg-pattern#{$suffix} {x: $key; y: #ff0000 + "-suffix"; z: "prefix-" + .5}"##,
    r##".bg-pattern-transparent{x:rgba(0,0,0,0);y:"#ff0000-suffix";z:"prefix-0.5"}"##,
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    compression_does_not_change_sass_string_equality,
    r##"$c: transparent; a {
        same: x-#{$c} == #{x - $c};
        fallback: #{var(--color, $c)} == "var(--color, #{$c})";
    }"##,
    "a{same:true;fallback:true}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    operators_and_css_functions_build_expanded_sass_strings,
    "$c: transparent; $f: var; $r: ($c,); a {
        x: var(--color, $c); a: $c; b: #{$f}(--color, $c); d: foo($r...);
        e: x / $c; f: foo(a=$c); g: foo(.5, #ff0000); h: #{$f}($r...);
        u: -$c; p: +$c; s: /$c;
    }",
    "a{x:var(--color, transparent);a:rgba(0,0,0,0);b:var(--color, transparent);d:foo(transparent);e:x/transparent;f:foo(a=transparent);g:foo(0.5, #ff0000);h:var(transparent);u:-transparent;p:+transparent;s:/transparent}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    css_if_and_color_fallbacks_preserve_sass_equality,
    "$c: transparent; a {
        x: if(style(--q): $c; else: blue) == if(style(--q): #{$c}; else: blue);
        y: rgb(from $c r g b) == rgb(from #{$c} r g b);
        z: rgba(var(--rgb), .5) == rgba(var(--rgb), #{.5});
    }",
    "a{x:true;y:true;z:true}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    css_if_preserves_quoted_branches_and_inspected_values,
    r#"$c: transparent; a {
        same: if(style(--q): #{$c}; else: blue) == if(style(--q): "transparent"; else: blue);
        first: if(style(--q): "transparent"; style(--r): "red"; else: "blue");
        last: if(style(--q): #{$c}; sass(true): "quoted");
        colors: if(style(--q): hwb(0 0% 0%); else: null);
        lists: if(style(--q): ("a", "b"); else: [1, 2]);
    }"#,
    "a{same:false;first:if(style(--q): \"transparent\"; style(--r): \"red\"; else: \"blue\");\
       last:if(style(--q): transparent; else: \"quoted\");\
       colors:if(style(--q): hwb(0 0% 0%); else: null);\
       lists:if(style(--q): (\"a\", \"b\"); else: [1, 2])}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    concatenation_preserves_quoted_suffixes,
    r#"a {
        suffix: transparent + "-suffix";
        list: (a b) + "-suffix";
        sum: calc(1% + 1px) + "-suffix";
    }"#,
    r#"a{suffix:"transparent-suffix";list:"a b-suffix";sum:"calc(1% + 1px)-suffix"}"#,
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    operators_and_filter_fallbacks_preserve_sass_text,
    "$c: transparent; a {
        filters: saturate(var(--amount)) grayscale(var(--amount)) invert(var(--amount)) opacity(var(--amount));
        bool: true + $c; list: (a b) + $c; color: $c + (x y);
        minus: $c - x; string: x - $c; other: (a b) - $c;
    }",
    "a{filters:saturate(var(--amount)) grayscale(var(--amount)) invert(var(--amount)) opacity(var(--amount));\
       bool:truetransparent;list:a btransparent;color:transparentx y;\
       minus:transparent-x;string:x-transparent;other:a b-transparent}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    css_if_and_color_fallbacks_preserve_expanded_arguments,
    "$c: transparent; a {
        conditional: if(style(--q): $c; style(--r): #ff0000; else: .5);
        relative: rgb(from $c r g b);
        alpha: rgba(var(--rgb), .5);
        lab: lab(var(--l) .5 .25);
        color: color(srgb var(--r) .5 .25);
        hwb: hwb(var(--h) .5% 10%);
        direct: $c;
    }",
    "a{conditional:if(style(--q): transparent; style(--r): #ff0000; else: 0.5);\
       relative:rgb(from transparent r g b);alpha:rgba(var(--rgb), 0.5);\
       lab:lab(var(--l) 0.5 0.25);color:color(srgb var(--r) 0.5 0.25);\
       hwb:hwb(var(--h) 0.5% 10%);direct:rgba(0,0,0,0)}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
test!(
    dynamic_color_channels_and_alpha_preserve_fractional_values,
    "a {
        nested: color(srgb var(--ch) / .5);
        test: color(srgb var(--ch) .5);
        v: rgba(rgb(.5 20 30), var(--opacity));
    }",
    "a{nested:color(srgb var(--ch)/0.5);test:color(srgb var(--ch) 0.5);v:rgba(0.5, 20, 30, var(--opacity))}",
    grass::Options::default().style(grass::OutputStyle::Compressed)
);
