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

export function markdown({ builds, records, summary, counter }) {
  const fmt = x => x == null ? "n/a" : x.toFixed(2) + "%";
  const cols = ["instructions", "cliMs", "rssBytes", "nodeMs"];
  const row = (name, fn) => "| " + [name, ...cols.map(k => fmt(fn(k)))].join(" | ") + " |";
  const lines = [
    "### Grass project comparison",
    "",
    builds.base.revision + " → " + builds.candidate.revision,
    "",
    "Candidate change from base. Lower is better. Instruction source is " + counter + ".",
    "",
    "| Project | Instructions | CLI time | Peak RSS | Warm Node |",
    "|---|---:|---:|---:|---:|",
  ];
  for (const r of records) {
    lines.push(r.error ? `| ${r.name} | **ERROR** | | | |` : row(r.name, k => r.metrics[k]?.percent));
  }
  if (summary) {
    lines.push(row("Project median", k => summary[k]?.medianPercent));
    lines.push(row("Change in totals", k => summary[k]?.totalPercent));
    lines.push("", "Largest increases or smallest gains by project", "");
    const labels = { instructions: "Instructions", cliMs: "CLI time", rssBytes: "Peak RSS", nodeMs: "Warm Node" };
    for (const [key, m] of Object.entries(summary)) {
      lines.push(`- ${labels[key]} — ${m.worst} (${fmt(m.worstPercent)})`);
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
