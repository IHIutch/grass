// The pinned Tabler entry has one flat rule for this selector. An earlier
// whitespace difference already makes the whole stylesheet compare unequal.
export function checkTablerRule(actual, expected) {
  const rule = /(?:^|[{}])(\.bg-pattern-transparent\{[^{}]*\})/;
  const reference = expected.toString().match(rule)?.[1];
  if (!reference) throw new Error("Dart Sass did not emit Tabler's .bg-pattern-transparent rule");
  if (actual.toString().match(rule)?.[1] !== reference) {
    throw new Error("Tabler's .bg-pattern-transparent rule is missing or differs from Dart Sass");
  }
}
