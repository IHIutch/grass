export function median(values) {
  const sorted = values.toSorted((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

const delta = (base, candidate) => 100 * (candidate - base) / base;

export function compareMetric(base, candidate) {
  return { base, candidate, percent: delta(base, candidate) };
}

export function validateMetric(key, value) {
  if (!Number.isFinite(value) || value <= 0) throw new Error("Invalid metric " + key);
}

export function summarize(samples, warmups) {
  const kept = samples.slice(warmups);
  const result = {};
  for (const key of Object.keys(kept[0].base)) {
    const column = role => kept.map(pair => pair[role][key]);
    const values = [...column("base"), ...column("candidate")];
    if (values.every(x => x === null)) continue;
    for (const value of values) validateMetric(key, value);
    result[key] = compareMetric(median(column("base")), median(column("candidate")));
  }
  return result;
}

// JSON ranks percentage changes, while Markdown ranks changes in measured units.
function projectChanges(records, change) {
  const summary = {};
  for (const { key } of columns) {
    const projects = records.filter(r => !r.synthetic && r.metrics?.[key]);
    if (!projects.length) continue;
    const rows = projects.map(r => r.metrics[key]);
    const total = role => rows.reduce((sum, row) => sum + row[role], 0);
    const changes = rows.map(change);
    const worst = Math.max(...changes);
    summary[key] = {
      totals: key === "rssBytes" ? null : { base: total("base"), candidate: total("candidate") },
      median: median(changes),
      worst,
      project: projects[changes.indexOf(worst)].name,
    };
  }
  return summary;
}

export function aggregate(records) {
  if (records.some(r => r.error)) return null;
  const changes = projectChanges(records, m => m.percent);
  const summary = {};
  for (const [key, m] of Object.entries(changes)) {
    summary[key] = {
      medianPercent: m.median,
      ...(m.totals ? { totalPercent: delta(m.totals.base, m.totals.candidate) } : {}),
      worst: m.project,
      worstPercent: m.worst,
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
    let name = r.synthetic ? r.name + " (synthetic)" : r.name;
    if (r.error) name += " **ERROR**";
    if (r.diagnosticsDiffer) name += " (diagnostics differ)";
    if (r.partialPairs) name += ` (${r.partialPairs} measured ${r.partialPairs === 1 ? "pair" : "pairs"})`;
    lines.push(row(name, ({ key }) => pair(key, r.metrics?.[key])));
  }
  const changes = projectChanges(records, m => m.candidate - m.base);
  if (summary) {
    lines.push(row("Project totals", ({ key }) => pair(key, changes[key]?.totals)));
    lines.push(row("Median project change", ({ key }) => changes[key] ? signed(key, changes[key].median) : "n/a"));
  } else {
    lines.push("", "Incomplete comparison. See the artifact and logs for failures.");
  }
  if (Object.keys(changes).length) {
    lines.push("", summary ? "Largest increases or smallest gains by project" :
      "Largest observed increases or smallest gains among completed measurements", "");
    for (const { key, label, unit } of columns) {
      if (!changes[key]) continue;
      const { project, worst } = changes[key];
      const amount = signed(key, worst) + (unit ? " " + unit : "");
      lines.push(`- ${label} — ${project} (${amount})`);
    }
  }
  const lineCount = text => text.split("\n").length - 1;
  for (const { name, checks } of records.filter(r => r.diagnosticsDiffer)) {
    const [before, after] = [checks.base, checks.candidate].map(check => lineCount(check.stderr));
    lines.push("", `**Diagnostics differ** — ${name} printed ${before} → ${after} lines. ` +
      "Compare its `checks.base.stderr` and `checks.candidate.stderr` in `results.json`.");
  }
  for (const r of regressions(records)) {
    lines.push("", `**Review required** — ${r.name} exceeded the 1% instruction threshold.`);
  }
  return lines.join("\n") + "\n";
}

export function regressions(records) {
  return records.filter(record => record.metrics?.instructions?.percent > 1);
}

export function logProject(record) {
  console.error(record.name, record.error ?? record.metrics);
  if (record.mapped) console.error(record.name, "maps on", record.mapped.error ?? record.mapped.metrics);
}

// Failures suppress aggregate claims, never completed rows or their warnings.
export function finishReport(report) {
  const { records, config } = report;
  const mapped = records.filter(r => r.mapped).map(r =>
    r.mapped.error || r.mapped.metrics ? r.mapped : { name: r.name, error: r.error ?? "Maps not measured" });
  const all = [...records, ...mapped];
  const incomplete = all.some(r => r.error);
  report.summary = incomplete ? null : aggregate(records);
  let text = markdown(report);
  if (config.sourceMaps) {
    report.mappedSummary = incomplete ? null : aggregate(mapped);
    text = "## Source maps off\n\n" + text + "\n## Source maps on\n\n" +
      markdown({ ...report, records: mapped, summary: report.mappedSummary });
  }
  return { text, failed: incomplete || regressions(all).length > 0 };
}
