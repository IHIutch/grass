#[macro_use]
mod macros;

test!(
    scoping_var_decl_inner_ruleset,
    "a {\n  $color: red;\n  b {\n    $color: blue;\n  }\n  color: $color;\n}\n",
    "a {\n  color: blue;\n}\n"
);
test!(
    basic_global,
    "a {\n  $color: red !global;\n}\n\nb {\n  color: $color;\n}\n",
    "b {\n  color: red;\n}\n"
);
test!(
    global_inserted_into_local_and_global_scopes,
    "$foo: 42;\n\n.foo {\n  content: $foo;\n  $foo: 1337 !global;\n  content: $foo;\n}\n\n.bar {\n  content: $foo;\n}\n",
    ".foo {\n  content: 42;\n  content: 1337;\n}\n\n.bar {\n  content: 1337;\n}\n"
);
test!(
    global_in_mixin,
    "$y: a;\n@mixin foo {\n  $y: b !global;\n}\na {\n  @include foo;\n  color: $y;\n}\n",
    "a {\n  color: b;\n}\n"
);
test!(
    local_variable_exists_in_fn_mixin_scope,
    "@function exists-fn($name) {
        @return variable-exists($name);
    }

    @mixin exists-mixin($name) {
        color: variable-exists($name);
    }

    a {
        $x: foo;
        @include exists-mixin(x);
        color: exists-fn(x);
    }",
    "a {\n  color: false;\n  color: false;\n}\n"
);
// dart-sass 1.97.3 verified: the propagation semantics were already correct (every scope resolves
// $a to orange, the final reassignment) — only the emission order was stale. Nested rules hoist out
// in written order relative to the containing rule's own trailing declaration, same mechanism as
// mixins.rs's mixin_ruleset_and_style: the innermost `a b c d` block emits first, `a` last.
test!(
    variable_redeclarations_propagate_to_outer_scopes,
    "
    a {
        $a: red;
        b {
            $a: blue;
            c {
                d {
                    $a: orange;
                    color: $a;
                }
                color: $a;
            }
            color: $a;
        }
        color: $a;
    }
    ",
    "a b c d {\n  color: orange;\n}\na b c {\n  color: orange;\n}\na b {\n  color: orange;\n}\na {\n  color: orange;\n}\n"
);
test!(
    local_variable_exists_in_inner_fn_mixin_scope,
    "a {
        $x: foo;
    
        a {
            @function exists-fn-inner($name) {
                @return variable-exists($name);
            }
    
            @mixin exists-mixin-inner($name) {
                color: variable-exists($name);
            }
    
            color: exists-fn-inner(x);
            @include exists-mixin-inner(x);
        }
    }",
    "a a {\n  color: true;\n  color: true;\n}\n"
);
// A closure captured before a later declaration in the same (or an enclosing)
// style-rule scope still sees that declaration, as in dart-sass 1.101.0.
test!(
    local_mixin_sees_later_local_mixin,
    ".a {\n  @mixin m { @include n; }\n  @mixin n { x: y; }\n  @include m;\n}\n",
    ".a {\n  x: y;\n}\n"
);
test!(
    local_function_sees_later_local_function,
    ".a {\n  @function f() { @return g(); }\n  @function g() { @return 1; }\n  b: f();\n}\n",
    ".a {\n  b: 1;\n}\n"
);
test!(
    escaped_local_mixin_sees_later_mixin_in_enclosing_scope,
    "@use \"sass:meta\";\n$m: null;\n.a {\n  .b {\n    @mixin m { @include n; }\n    $m: meta.get-mixin(m) !global;\n  }\n  @mixin n { x: y; }\n  .c { @include meta.apply($m); }\n}\n",
    ".a .c {\n  x: y;\n}\n"
);
test!(
    escaped_local_function_sees_later_function_in_enclosing_scope,
    "@use \"sass:meta\";\n$f: null;\n.a {\n  .b {\n    @function f() { @return g(); }\n    $f: meta.get-function(f) !global;\n  }\n  @function g() { @return 2; }\n  .c { b: meta.call($f); }\n}\n",
    ".a .c {\n  b: 2;\n}\n"
);
