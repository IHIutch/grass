export function median(values) {
  const sorted = values.toSorted((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

const delta = (base, candidate) => 100 * (candidate - base) / base;

export function summarize(samples, warmups) {
  const kept = samples.slice(warmups);
  const result = {};
  for (const key of Object.keys(kept[0].base)) {
    const column = role => kept.map(pair => pair[role][key]);
    const values = [...column("base"), ...column("candidate")];
    if (values.every(x => x === null)) continue;
    if (!values.every(x => Number.isFinite(x) && x > 0)) throw new Error("Invalid metric " + key);
    const base = median(column("base"));
    const candidate = median(column("candidate"));
    result[key] = { base, candidate, percent: delta(base, candidate) };
  }
  return result;
}

export function aggregate(records) {
  if (records.some(r => r.error)) return null;
  const projects = records.filter(r => !r.synthetic);
  const summary = {};
  for (const key of Object.keys(projects[0].metrics)) {
    const rows = projects.map(r => r.metrics[key]);
    const total = role => rows.reduce((sum, row) => sum + row[role], 0);
    const worst = rows.reduce((a, b) => a.percent >= b.percent ? a : b);
    summary[key] = {
      medianPercent: median(rows.map(r => r.percent)),
      ...(key === "rssBytes" ? {} : { totalPercent: delta(total("base"), total("candidate")) }),
      worst: projects[rows.indexOf(worst)].name,
      worstPercent: worst.percent,
    };
  }
  return summary;
}

const columns = [
  { key: "instructions", label: "Instructions" },
  { key: "cliMs", label: "CLI time", unit: "ms" },
  { key: "rssBytes", label: "Peak RSS", unit: "MiB" },
  { key: "nodeMs", label: "Warm Node", unit: "ms" },
];

function format(key, value) {
  if (key === "instructions") return value.toLocaleString("en-US");
  return (key === "rssBytes" ? value / 2 ** 20 : value).toFixed(3);
}

function pair(key, metric) {
  return metric ? format(key, metric.base) + " → " + format(key, metric.candidate) : "n/a";
}

function signed(key, value) {
  return (value > 0 ? "+" : "") + format(key, value);
}

// Keep the percentage-based JSON summary and gate independent of display units.
function projectChanges(projects, key) {
  const rows = projects.map(p => p.metrics[key]);
  const changes = rows.map(m => m.candidate - m.base);
  const worst = Math.max(...changes);
  const total = role => rows.reduce((sum, m) => sum + m[role], 0);
  return {
    totals: key === "rssBytes" ? null : { base: total("base"), candidate: total("candidate") },
    median: median(changes),
    worst,
    project: projects[changes.indexOf(worst)].name,
  };
}

export function markdown({ builds, records, summary, counter }) {
  const row = (name, fn) => "| " + [name, ...columns.map(fn)].join(" | ") + " |";
  const lines = [
    "### Grass project comparison",
    "",
    builds.base.revision + " → " + builds.candidate.revision,
    "",
    "Base → candidate medians. Lower is better. Instruction source is " + counter + ".",
    "",
    row("Project", ({ label, unit }) => unit ? label + " (" + unit + ")" : label),
    "|---|---:|---:|---:|---:|",
  ];
  for (const r of records) {
    const name = r.synthetic ? r.name + " (synthetic)" : r.name;
    lines.push(r.error ? `| ${name} | **ERROR** | | | |` : row(name, ({ key }) => pair(key, r.metrics[key])));
  }
  if (summary) {
    const projects = records.filter(r => !r.synthetic);
    const changes = Object.fromEntries(Object.keys(summary).map(key => [key, projectChanges(projects, key)]));
    lines.push(row("Project totals", ({ key }) => pair(key, changes[key]?.totals)));
    lines.push(row("Median project change", ({ key }) => changes[key] ? signed(key, changes[key].median) : "n/a"));
    lines.push("", "Largest increases or smallest gains by project", "");
    for (const { key, label, unit } of columns) {
      if (!changes[key]) continue;
      const { project, worst } = changes[key];
      const amount = signed(key, worst) + (unit ? " " + unit : "");
      lines.push(`- ${label} — ${project} (${amount})`);
    }
  } else {
    lines.push("", "Incomplete comparison. See the artifact and logs for failures.");
  }
  for (const r of regressions(records)) {
    lines.push("", `**Review required** — ${r.name} exceeded the 1% instruction threshold.`);
  }
  return lines.join("\n") + "\n";
}

export function regressions(records) {
  return records.filter(record => !record.error && record.metrics.instructions?.percent > 1);
}
