#!/bin/bash
# How large the engine is: Rust tokens per layer without comments and tests,
# lines of code, the size of a stripped program that only has the engine, and
# the lines that no check runs. usage: size.sh [list]
# "list" prints those lines.
cd "$(dirname "$0")/.." || exit 1
cargo=$HOME/.cargo/bin/cargo
export LIST=$1
perl -0777 -e '
  my (%tokens, %lines, $tokens, $lines);
  for my $file (split /\n/, `find src -name "*.rs"`) {
    open my $f, "<", $file; my $text = <$f>;
    $text =~ s/^#\[cfg\(test\)\]\nmod \w+ \{.*?^\}\n//gms;
    my $string = qr/b?"(?:[^"\\]|\\.)*"|b?r(#*)".*?"\g{-1}|b?\x27(?:[^\x27\\]|\\.[^\x27]*)\x27/s;
    $text =~ s{($string)|//[^\n]*|/\*.*?\*/}{$1 // " "}gse;
    my $n = () = $text =~ /\S/ ? $text =~ m{(?:b?"(?:[^"\\]|\\.)*"|b?r"[^"]*"|b?r#".*?"#|b?\x27(?:[^\x27\\]|\\.[^\x27]*)\x27|\x27?\w+(?:\.\d\w*)?|::|->|=>|\.\.=|\.\.|&&|\|\||<<=|>>=|<<|[-+*/%^&|=!<>]=|\S)}gs : ();
    my $l = grep { /\S/ } split /\n/, $text;
    my ($layer) = $file =~ m{^src/([^/.]+)};
    $tokens{$layer} += $n; $lines{$layer} += $l; $tokens += $n; $lines += $l;
    push @files, [$n, $file];
  }
  printf "%-9s %7d tokens %6d lines\n", $_, $tokens{$_}, $lines{$_} for sort { $tokens{$b} <=> $tokens{$a} } keys %tokens;
  printf "%-9s %7d tokens %6d lines\n", "all", $tokens, $lines;
  printf "largest: %s\n", join ", ", map { "$_->[1] $_->[0]" } (sort { $b->[0] <=> $a->[0] } @files)[0 .. 5];
'
out=target/size; mkdir -p $out
bin=$(ls "$("$HOME/.cargo/bin/rustc" --print sysroot)"/lib/rustlib/*/bin/llvm-profdata) ||
  { echo "needs \`rustup component add llvm-tools\` in this folder"; exit 1; }
bin=$(dirname "$bin")
{
  "$cargo" build -q --release -p new-engine --example compile && strip -o $out/engine target/release/examples/compile &&
    echo "stripped program: $(stat -f %z $out/engine) bytes"
} &
(
  export RUSTFLAGS=-Cinstrument-coverage LLVM_PROFILE_FILE=$PWD/$out/%p-%m.profraw
  rm -f $out/*.profraw
  "$cargo" build -q --profile spec -p harness --target-dir $out || exit 1
  "$out/spec/compare" spec --root target/sass-spec/spec > /dev/null
  "$out/spec/compare" projects --root target/expected > /dev/null
  "$bin/llvm-profdata" merge -sparse $out/*.profraw -o $out/all.profdata
  "$bin/llvm-cov" show "$out/spec/compare" -instr-profile=$out/all.profdata --show-instantiations=false $(find "$PWD/src" -name '*.rs') > $out/lines
  perl -ne '
    if (m{^(?:.*/)?(src/\S+\.rs):$}) { $file = $1; $tests = 0 }
    if (/^\s*(\d+)\|\s*([\d.]+[kMG]?)\|(.*)/) {
      $tests = 1 if $3 =~ /^mod tests/; next if $tests;
      $all++; if ($2 eq "0") { $never++; print "$file:$1:$3\n" if $ENV{LIST} }
    }
    END { print "lines that no check runs: $never of $all\n" }' $out/lines
) &
wait
