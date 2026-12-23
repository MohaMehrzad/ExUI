/** Only offer the agent form for flat string assignments that can be round-tripped
 * without reformatting. Tables, multiline strings and all other TOML stay in the file editor. */
export function agentFields(source: string): Record<string, string> | null {
  const values: Record<string, string> = Object.create(null);
  for (const line of source.split(/\r?\n/)) {
    if (!line.trim() || line.trim().startsWith("#")) continue;
    const m = /^\s*([\w-]+)\s*=\s*("(?:[^"\\]|\\.)*")\s*(?:#.*)?$/.exec(line);
    if (!m || m[1]! in values) return null;
    try {
      values[m[1]!] = JSON.parse(m[2]!) as string;
    } catch {
      return null;
    }
  }
  return values;
}

export function setAgentField(source: string, key: string, value: string) {
  if (!/^[\w-]+$/.test(key) || !agentFields(source)) throw new Error("Edit this TOML in the file editor.");
  const newline = source.includes("\r\n") ? "\r\n" : "\n";
  let found = false;
  const lines = source.split(/\r?\n/).map((line) => {
    const m = /^(\s*([\w-]+)\s*=\s*)"(?:[^"\\]|\\.)*"(.*)$/.exec(line);
    if (m?.[2] !== key) return line;
    found = true;
    if (!value && (key === "model" || key === "model_reasoning_effort")) return m[3]!.trimStart();
    return `${m[1]}${JSON.stringify(value)}${m[3]}`;
  });
  if (!found && value) lines.splice(lines.at(-1) === "" ? lines.length - 1 : lines.length, 0, `${key} = ${JSON.stringify(value)}`);
  return lines.join(newline);
}

export type Decision = "prompt" | "allow" | "forbidden";

export function prefixRule(command: string, decision: Decision): string | null {
  // No shell expansion, quoting or wildcard syntax. Exact argv prefixes only.
  const args = command.trim().split(/[ \t]+/);
  if (!args.length || !args.every((v) => /^[a-zA-Z0-9_./:@+=,-]+$/.test(v))) return null;
  return `prefix_rule(pattern=[${args.map((v) => JSON.stringify(v)).join(", ")}], decision="${decision}")\n`;
}
