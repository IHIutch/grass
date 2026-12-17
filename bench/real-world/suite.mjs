import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { prepareProject } from "./fixtures.mjs";
import { measure, startNative } from "./measure.mjs";

export async function compare(report, work) {
  const { config } = report;
  const { base, candidate } = report.builds;
  if (base.rustc !== candidate.rustc) throw new Error("Toolchains differ");
  for (const key of config.routine ? ["cli"] : ["cli", "node"]) {
    if (base[key].path === candidate[key].path) throw new Error("Reused build path");
    if (base[key].hash === candidate[key].hash) console.error(key, "artifacts are byte-identical");
  }
  const workers = config.routine ? null : {};
  try {
    if (workers) {
      for (const role of ["base", "candidate"]) workers[role] = startNative(report.builds[role].node.path);
    }

    const { projects } = JSON.parse(readFileSync(new URL("./manifest.json", import.meta.url)));
    const selected = config.routine ? ["uswds", "bootstrap", "bulma", "tabler"].map(name => {
      const project = projects.find(p => p.name === name);
      if (!project) throw new Error("Missing fixture " + name);
      return project;
    }).concat({ name: "extend", synthetic: true }) : projects;

    for (const project of selected) {
      const record = { name: project.name, commit: project.commit, synthetic: !!project.synthetic, samples: [] };
      report.records.push(record);
      const dir = join(work, "fixture");
      try {
        mkdirSync(dir);
        const fixture = project.synthetic ? {
          repo: process.cwd(), entry: resolve("bench/fixtures/extend-synth.scss"), paths: [resolve("bench/fixtures")],
        } : prepareProject(project, dir, !config.routine);
        await measure(record, fixture, dir, report.builds, workers, config);
        console.error(project.name, record.error ?? record.metrics);
        if (record.mapped) console.error(project.name, "maps on", record.mapped.error ?? record.mapped.metrics);
      } catch (error) {
        record.error = error.message;
        console.error(project.name, error);
      } finally {
        rmSync(dir, { recursive: true, force: true });
      }
    }
  } finally {
    for (const worker of Object.values(workers ?? {})) worker.stop();
  }
}
