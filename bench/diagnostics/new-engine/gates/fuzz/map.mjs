// Reads source maps.
const digits = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';

// Each mapping as "line:column of the CSS > file line:column".
export function decode(files, mappings) {
  const last = [0, 0, 0, 0], all = [];
  mappings.split(';').forEach((line, i) => {
    last[0] = 0;
    for (const mapping of line.split(',').filter(m => m)) {
      let value = 0, shift = 0, field = 0;
      for (const c of mapping) {
        const digit = digits.indexOf(c);
        value += (digit & 31) << shift;
        shift += 5;
        if (digit & 32) continue;
        last[field++] += value & 1 ? -(value >> 1) : value >> 1;
        value = shift = 0;
      }
      all.push(`${i + 1}:${last[0] + 1} > ${files[last[1]]} ${last[2] + 1}:${last[3] + 1}`);
    }
  });
  return all;
}

// The first mapping that only one of them has: `null` if they are the same.
// A map is [files, mappings].
export function difference(ours, theirs) {
  const [a, b] = [theirs, ours].map(map => decode(...map));
  const at = a.findIndex((mapping, i) => mapping !== b[i]);
  if (at < 0 && a.length === b.length) return null;
  return [a[at < 0 ? a.length : at], b[at < 0 ? a.length : at]];
}

// What the engine prints: the files, one per line, and the mappings.
export function read(text) {
  const files = text.split('\n'), mappings = files.pop();
  return [files, mappings];
}
