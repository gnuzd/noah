/** The Runtime card's half of a compose file: what it shows and what it writes
 *  back. Line-based on purpose — the file may be hand-edited, so everything the
 *  card does not own must survive a round trip byte for byte. */

/** compose's own restart policies, in the order the card offers them. */
export const POLICIES = ["unless-stopped", "always", "on-failure", "no"] as const;

export type Runtime = {
  policy: string;
  /** Path for the container healthcheck; empty means no healthcheck. */
  path: string;
  /** Containers per compose service, from `deploy.replicas`. */
  scale: Record<string, number>;
  /** The stack defines its own healthcheck: the card must not overwrite it. */
  foreign: boolean;
};

type Block = { name: string; start: number; end: number; indent: number };

const key = (line: string) =>
  line
    .trim()
    .replace(/^["']|["']$/g, "")
    .split(":")[0];

const indentOf = (line: string) => line.length - line.trimStart().length;

const quiet = (line: string) => !line.trim() || line.trim().startsWith("#");

/** Every service under `services:`, with the line range it owns. */
function blocks(lines: string[]): Block[] {
  const head = lines.findIndex((line) => /^services:\s*$/.test(line));
  if (head < 0) return [];
  const found: Block[] = [];
  let indent = 0;
  for (let i = head + 1; i < lines.length; i++) {
    if (quiet(lines[i])) continue;
    const own = indentOf(lines[i]);
    if (own === 0) break;
    if (!indent) indent = own;
    if (own === indent) found.push({ name: key(lines[i]), start: i, end: lines.length, indent });
  }
  for (let i = 0; i < found.length; i++) {
    let end = found[i + 1]?.start ?? lines.length;
    for (let j = found[i].start + 1; j < end; j++) {
      if (!quiet(lines[j]) && indentOf(lines[j]) <= found[i].indent) {
        end = j;
        break;
      }
    }
    while (end > found[i].start + 1 && quiet(lines[end - 1])) end--;
    found[i].end = end;
  }
  return found;
}

/** Index of a field line inside a block, or -1. */
function field(lines: string[], block: Block, name: string, indent = block.indent + 2): number {
  for (let i = block.start + 1; i < block.end; i++) {
    if (indentOf(lines[i]) === indent && key(lines[i]) === name) return i;
  }
  return -1;
}

/** The container-side port of the first short-syntax mapping, or null. */
function containerPort(lines: string[], block: Block): number | null {
  const at = field(lines, block, "ports");
  if (at < 0) return null;
  const own = indentOf(lines[at]);
  for (let i = at + 1; i < block.end; i++) {
    const line = lines[i];
    if (quiet(line)) continue;
    if (indentOf(line) <= own) return null;
    if (!line.trim().startsWith("-")) continue;
    const parts = line
      .trim()
      .replace(/^-\s*/, "")
      .replace(/["']/g, "")
      .split(":");
    const port = Number((parts.at(-1) ?? "").split("/")[0].split("-")[0]);
    if (Number.isInteger(port) && port > 0) return port;
  }
  return null;
}

/** A test we wrote, so turning the gate off removes ours and leaves theirs. */
const OURS = /wget -q -O- http:\/\/127\.0\.0\.1:\d+\//;

const healthLines = (pad: string, port: number, path: string) => [
  `${pad}healthcheck:`,
  `${pad}  test: ["CMD-SHELL", "wget -q -O- http://127.0.0.1:${port}${path} || exit 1"]`,
  `${pad}  interval: 10s`,
  `${pad}  timeout: 3s`,
  `${pad}  retries: 5`,
  `${pad}  start_period: 10s`,
];

export function readRuntime(compose: string): Runtime {
  const lines = compose.split("\n");
  const all = blocks(lines);
  const scale: Record<string, number> = {};
  for (const block of all) {
    const deploy = field(lines, block, "deploy");
    const replicas = deploy < 0 ? -1 : field(lines, block, "replicas", indentOf(lines[deploy]) + 2);
    const count = replicas < 0 ? 1 : Number(lines[replicas].split(":")[1]);
    scale[block.name] = Number.isInteger(count) && count > 0 ? count : 1;
  }
  const first = all[0];
  if (!first) return { policy: "unless-stopped", path: "", scale, foreign: false };
  const restart = field(lines, first, "restart");
  const policy = restart < 0 ? "unless-stopped" : lines[restart].split(":")[1].trim();
  const health = field(lines, first, "healthcheck");
  if (health < 0) return { policy, path: "", scale, foreign: false };
  const range = lines.slice(health, first.end).join("\n");
  const mine = range.match(OURS);
  if (!mine) return { policy, path: "", scale, foreign: true };
  const path = range.match(/127\.0\.0\.1:\d+(\/[^\s"]*)/)?.[1] ?? "";
  return { policy, path, scale, foreign: false };
}

/** Host-side ports a stack publishes in its compose file, including ranges. */
export function publishedPorts(compose: string): number[] {
  const lines = compose.split("\n");
  const ports = new Set<number>();
  for (const block of blocks(lines)) {
    const at = field(lines, block, "ports");
    if (at < 0) continue;
    const own = indentOf(lines[at]);
    for (let i = at + 1; i < block.end; i++) {
      const line = lines[i];
      if (quiet(line)) continue;
      if (indentOf(line) <= own) break;
      const entry = line.trim();
      if (!entry.startsWith("-")) continue;
      const raw = entry
        .slice(1)
        .trim()
        .replace(/^["']|["']$/g, "")
        .split("#")[0]
        .trim();
      const parts = raw.split(":");
      if (parts.length < 2) continue;
      const host = parts[parts.length - 2].split("/")[0];
      const range = /^(\d+)(?:-(\d+))?$/.exec(host);
      if (!range) continue;
      const first = Number(range[1]);
      const last = Number(range[2] ?? range[1]);
      if (last < first || last - first > 256) continue;
      for (let port = first; port <= last; port++) {
        if (port > 0 && port < 65536) ports.add(port);
      }
    }
  }
  return [...ports].sort((a, b) => a - b);
}

const escapeRegex = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Replace the image of every compose service that currently uses `from`. */
export function replaceImage(compose: string, from: string, to: string): string {
  if (!from || !to || from === to) return compose;
  const source = from.endsWith(":latest")
    ? `${escapeRegex(from.slice(0, -7))}(?::latest)?`
    : escapeRegex(from);
  const pattern = new RegExp(`^(\\s*image:\\s*)(["']?)${source}\\2(\\s*(?:#.*)?)$`, "gm");
  return compose.replace(pattern, (_, head, quote, tail) => `${head}${quote}${to}${quote}${tail}`);
}

export type Resources = {
  /** deploy.resources.limits.cpus */
  cpus: string;
  /** deploy.resources.limits.memory */
  memory: string;
  /** storage_opt.size for the container writable layer; empty means no limit */
  disk: string;
};

/** Resource limits each service declares, read from the same lines the writer
 *  owns so a hand-edited compose file round-trips. */
export function readResources(compose: string): Record<string, Resources> {
  const lines = compose.split("\n");
  const found: Record<string, Resources> = {};
  for (const block of blocks(lines)) {
    const value = (name: string, indent: number) => {
      const at = field(lines, block, name, indent);
      if (at < 0) return "";
      return lines[at]
        .slice(lines[at].indexOf(":") + 1)
        .trim()
        .replace(/^["']|["']$/g, "");
    };
    const deploy = field(lines, block, "deploy");
    const resources =
      deploy < 0 ? -1 : field(lines, block, "resources", indentOf(lines[deploy]) + 2);
    const limits =
      resources < 0 ? -1 : field(lines, block, "limits", indentOf(lines[resources]) + 2);
    const limitIndent = limits < 0 ? 0 : indentOf(lines[limits]) + 2;
    const storage = field(lines, block, "storage_opt");
    found[block.name] = {
      cpus: limits < 0 ? "" : value("cpus", limitIndent),
      memory: limits < 0 ? "" : value("memory", limitIndent),
      disk: storage < 0 ? "" : value("size", indentOf(lines[storage]) + 2),
    };
  }
  return found;
}

/** Writes cpu, memory and disk limits for the named services. Only the owned
 *  keys are touched; removing a limit prunes the mapping header it leaves empty. */
export function writeResources(
  compose: string,
  updates: Record<string, Partial<Resources>>,
): string {
  let lines = compose.split("\n");
  for (const [name, next] of Object.entries(updates)) {
    const set = (keys: string[], value: string | undefined) => {
      if (value === undefined) return;
      lines = setPath(lines, name, keys, value);
    };
    set(["deploy", "resources", "limits", "cpus"], next.cpus);
    set(["deploy", "resources", "limits", "memory"], next.memory);
    if (next.cpus !== undefined || next.memory !== undefined) {
      lines = pruneEmpty(lines, name, ["deploy", "resources", "limits"]);
      lines = pruneEmpty(lines, name, ["deploy", "resources"]);
      lines = pruneEmpty(lines, name, ["deploy"]);
    }
    set(["storage_opt", "size"], next.disk);
    if (next.disk !== undefined) lines = pruneEmpty(lines, name, ["storage_opt"]);
  }
  return lines.join("\n");
}

function setPath(lines: string[], name: string, keys: string[], value: string): string[] {
  const block = blocks(lines).find((entry) => entry.name === name);
  if (!block) return lines;
  let indent = block.indent + 2;
  let last = block.start;
  let depth = 0;
  for (; depth < keys.length; depth++) {
    const at = field(lines, block, keys[depth], indent);
    if (at < 0) break;
    last = at;
    indent += 2;
  }
  if (depth === keys.length) {
    if (value === "") return [...lines.slice(0, last), ...lines.slice(last + 1)];
    const pad = " ".repeat(indentOf(lines[last]));
    const body = keys.at(-1) === "cpus" ? `"${value}"` : value;
    return [...lines.slice(0, last), `${pad}${keys.at(-1)}: ${body}`, ...lines.slice(last + 1)];
  }
  if (value === "") return lines;
  const own = indent;
  const added: string[] = [];
  for (let i = depth; i < keys.length; i++) {
    const pad = " ".repeat(own + (i - depth) * 2);
    if (i === keys.length - 1) {
      const body = keys[i] === "cpus" ? `"${value}"` : value;
      added.push(`${pad}${keys[i]}: ${body}`);
    } else {
      added.push(`${pad}${keys[i]}:`);
    }
  }
  return [...lines.slice(0, last + 1), ...added, ...lines.slice(last + 1)];
}

/** Drops a mapping header (and its empty children) once its last owned key is gone. */
function pruneEmpty(lines: string[], name: string, path: string[]): string[] {
  const block = blocks(lines).find((entry) => entry.name === name);
  if (!block) return lines;
  let indent = block.indent + 2;
  let at = -1;
  for (const key of path) {
    at = field(lines, block, key, indent);
    if (at < 0) return lines;
    indent += 2;
  }
  if (!/\:\s*$/.test(lines[at])) return lines;
  for (let i = at + 1; i < block.end; i++) {
    if (quiet(lines[i])) continue;
    if (indentOf(lines[i]) > indentOf(lines[at])) return lines;
    break;
  }
  return [...lines.slice(0, at), ...lines.slice(at + 1)];
}

export function writeRuntime(compose: string, runtime: Runtime): string {
  const lines = compose.split("\n");
  // bottom-up, so edits in a later block cannot shift an earlier block's lines
  for (const block of blocks(lines).reverse()) {
    const pad = " ".repeat(block.indent + 2);
    const edits: { from: number; to: number; text: string[] }[] = [];

    const restart = field(lines, block, "restart");
    const policy = [`${pad}restart: ${runtime.policy}`];
    if (restart < 0) edits.push({ from: block.start + 1, to: block.start + 1, text: policy });
    else edits.push({ from: restart, to: restart + 1, text: policy });

    const count = runtime.scale[block.name];
    const deploy = field(lines, block, "deploy");
    const replicas = deploy < 0 ? -1 : field(lines, block, "replicas", indentOf(lines[deploy]) + 2);
    if (Number.isInteger(count) && count > 0) {
      const line = [`${pad}  replicas: ${count}`];
      if (deploy < 0) edits.push({ from: block.end, to: block.end, text: [`${pad}deploy:`, ...line] });
      else if (replicas < 0) edits.push({ from: deploy + 1, to: deploy + 1, text: line });
      else edits.push({ from: replicas, to: replicas + 1, text: line });
    } else if (replicas >= 0) {
      edits.push({ from: replicas, to: replicas + 1, text: [] });
    }

    const health = field(lines, block, "healthcheck");
    const own = health >= 0 && OURS.test(lines.slice(health, block.end).join("\n"));
    if (runtime.foreign) {
      // the stack wrote its own healthcheck: nothing here owns it
    } else if (runtime.path.trim() && containerPort(lines, block)) {
      const body = healthLines(pad, containerPort(lines, block)!, runtime.path.trim());
      if (health < 0) {
        edits.push({ from: block.end, to: block.end, text: body });
      } else {
        let end = health + 1;
        while (end < block.end && !quiet(lines[end]) && indentOf(lines[end]) > block.indent + 2) end++;
        edits.push({ from: health, to: end, text: body });
      }
    } else if (own) {
      let end = health + 1;
      while (end < block.end && !quiet(lines[end]) && indentOf(lines[end]) > block.indent + 2) end++;
      edits.push({ from: health, to: end, text: [] });
    }

    for (const edit of edits.sort((a, b) => b.from - a.from)) {
      lines.splice(edit.from, edit.to - edit.from, ...edit.text);
    }
  }
  return lines.join("\n");
}