// The functions of `sass:map` that go into maps within maps, and those of
// `sass:math`.
export function functions({below, rarely, pick, times}) {
  const key = () => pick(['a', 'b', 'c', '"a"', '1', 'null']);
  const map = depth => {
    if (rarely(6)) return pick(['()', 'map.remove((a: 1), a)']);
    const keys = [...new Set(times(1 + below(3), () => pick(['a', 'b', 'c', 'd', '1'])))];
    return `(${keys.map(k => `${k}: ${depth ? pick([() => map(depth - 1), () => map(depth - 1), leaf])() : leaf()}`).join(', ')})`;
  };
  const leaf = () => pick(['1', 'x', '()', 'null', '(1 2)', '[]', '"s"', '2px']);
  const keys = () => times(1 + below(3), key).join(', ');
  const ofMaps = depth => pick([
    () => `map.deep-merge(${nested(depth)}, ${nested(depth)})`,
    () => `map.deep-merge(${nested(depth)}, ${nested(depth)})`,
    () => `map.deep-remove(${nested(depth)}, ${keys()})`,
    () => `map.merge(${nested(depth)}, ${keys()}, ${nested(depth)})`,
    () => `map.set(${nested(depth)}, ${keys()}, ${leaf()})`,
    () => `map.remove(${nested(depth)}, ${keys()})`,
  ])();
  const nested = depth => rarely(40) ? leaf() : depth && rarely(2) ? ofMaps(depth - 1) : pick(['$m', '$n', map(2), map(1)]);

  const number = units => (rarely(4) ? '-' : '') + pick(['0', '1', '2', '.5', '3', '10', '45', '.25', '1.5', '100'])
    + pick(units);
  const plain = () => number(rarely(15) ? ['px'] : ['']);
  const length = () => number(rarely(20) ? ['', 's'] : ['px', 'px', 'in', 'cm', 'pt']);
  const alike = () => rarely(3) ? plain : length;
  const ofNumbers = () => {
    const some = alike();
    return pick([
      () => `math.pow(${plain()}, ${plain()})`,
      () => `math.log(${plain()}${pick(['', `, ${plain()}`, ', null'])})`,
      () => `math.${pick(['sqrt', 'asin', 'acos', 'atan'])}(${plain()})`,
      () => `math.${pick(['sin', 'cos', 'tan'])}(${number(rarely(20) ? ['px'] : ['', 'deg', 'rad', 'grad', 'turn'])})`,
      () => `math.atan2(${some()}, ${some()})`,
      () => `math.hypot(${times(1 + below(3), some).join(', ')})`,
      () => `math.clamp(${some()}, ${some()}, ${some()})`,
      () => `math.clamp($number: ${some()}, $min: ${some()}, $max: ${some()})`,
    ])();
  };
  // meta.inspect() would show digits in which V8 differs from other libraries.
  const value = () => rarely(3) ? ofNumbers() : `meta.inspect(${ofMaps(2)})`;
  const lines = times(1 + below(4), i => `  p${i}: ${value()};\n`).join('');
  return {'a.scss': '@use "sass:map";\n@use "sass:math";\n@use "sass:meta";\n'
    + `$m: ${map(2)};\n$n: ${map(2)};\na {\n${lines}  m: meta.inspect($m);\n}\n`};
}
