import { execFileSync } from "node:child_process";

/** One edge of a loop: `from` imports `to` by writing `specifier`. */
export interface Step {
  from: string;
  to: string;
  specifier: string;
}

/** One group of files with circular dependencies, as printed by `circular-deps-analyzer --json=-`. */
export interface CycleGroup {
  /** Paths relative to the analyzed root, with `/`. */
  files: string[];
  /** The import chain(s) as a sentence. */
  reason: string;
  /** Import loops that together cover every file in `files`. Each loop ends where it starts. */
  loops: Step[][];
}

/** Results per `binary + root`, so one lint run analyzes the project once instead of once per file. */
const cache = new Map<string, { time: number; groups: CycleGroup[] }>();

/** Runs the analyzer on `root` and returns its cycle groups, reused for `cacheMs` milliseconds. */
export function analyze(binary: string, root: string, cacheMs: number): CycleGroup[] {
  const key = `${binary}\0${root}`;
  const hit = cache.get(key);
  if (hit && Date.now() - hit.time < cacheMs) {
    return hit.groups;
  }

  let stdout: string;
  try {
    stdout = execFileSync(binary, [root, "--json=-"], {
      encoding: "utf8",
      maxBuffer: 256 * 1024 * 1024,
      stdio: ["ignore", "pipe", "pipe"],
    });
  } catch (err) {
    const { status, stdout: out, stderr, message } = err as {
      status?: number;
      stdout?: string;
      stderr?: string;
      message?: string;
    };
    // Exit code 1 means "cycles found"; the JSON is still on stdout.
    if (status === 1 && out) {
      stdout = out;
    } else {
      const detail = (stderr || message || "").toString().trim();
      throw new Error(`circular-deps: analyzer failed on ${root}: ${detail}`);
    }
  }

  const groups = (JSON.parse(stdout) as CycleGroup[]).map((group) => ({
    ...group,
    files: group.files.map(toPosix),
    loops: group.loops.map((steps) =>
      steps.map((step) => ({ ...step, from: toPosix(step.from), to: toPosix(step.to) })),
    ),
  }));
  cache.set(key, { time: Date.now(), groups });
  return groups;
}

export function toPosix(p: string): string {
  return p.replace(/\\/g, "/");
}

export function clearCache(): void {
  cache.clear();
}
