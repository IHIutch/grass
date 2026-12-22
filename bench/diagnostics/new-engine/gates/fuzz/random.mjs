// Random numbers that depend only on the seed, the area and the case.
export function random(seed, area, index) {
  let state = 0x811c9dc5;
  for (const c of `${seed} ${area} ${index}`) state = Math.imul(state ^ c.charCodeAt(0), 0x01000193) >>> 0;
  const next = () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = Math.imul(state ^ (state >>> 15), state | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return (t ^ (t >>> 14)) >>> 0;
  };
  // A number below `n`, whether something with odds of 1 in `n` happens, one
  // of a list, and a list of `n` made things.
  const below = n => next() % n;
  return {
    below,
    rarely: n => below(n) === 0,
    pick: list => list[below(list.length)],
    times: (n, make) => Array.from({length: n}, (_, i) => make(i)),
  };
}
