// Local release tooling. No network access. The private key is never bundled.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, randomUUID, sign } from "node:crypto";
import { chmodSync, existsSync, fsyncSync, closeSync, openSync, unlinkSync, lstatSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";

const project = fileURLToPath(new URL("../", import.meta.url));
const publicPath = join(project, "crates/cui-server/src/updates/release.pub");
const key = join(homedir(), ".config/exui-publisher/release.pem");
const data = process.env.EXUI_DATA_DIR || join(homedir(), "Library/Application Support/ExUI");
const feed = join(data, "updates/feed");
const raw = k => Buffer.from(k.export({format:"jwk"}).x, "base64url");

function write(path, value) {
  const tmp = path + "." + randomUUID();
  const fd = openSync(tmp, "wx", 0o600);
  try {
    writeFileSync(fd, value);
    fsyncSync(fd);
  } finally {
    closeSync(fd);
  }
  renameSync(tmp, path);
}

if (process.argv[2] === "--init") {
  assert(!existsSync(key) && !existsSync(publicPath), "Refusing to replace an existing signing identity");
  mkdirSync(dirname(key), { recursive:true, mode:0o700 });
  chmodSync(dirname(key), 0o700);
  const pair = generateKeyPairSync("ed25519");
  writeFileSync(key, pair.privateKey.export({format:"pem", type:"pkcs8"}), {mode:0o600, flag:"wx"});
  writeFileSync(publicPath, raw(pair.publicKey), {mode:0o644, flag:"wx"});
  console.log("Created the local ExUI release identity. Only the public key is in the project.");
} else {
  assert(process.argv.length === 2 || (process.argv.length === 3 && process.argv[2] === "--publisher"), "Usage: node scripts/publish-update.mjs [--init|--publisher]");
  const mode = lstatSync(key);
  assert(mode.isFile() && mode.uid === process.getuid() && (mode.mode & 0o077) === 0, "Protect the release key with chmod 600");
  const privateKey = createPrivateKey(readFileSync(key));
  assert(raw(createPublicKey(privateKey)).equals(readFileSync(publicPath)), "Release identity does not match");
  const dir = join(project, process.argv[2] === "--publisher" ? "target/publisher/release" : "target/release");
  const bin = join(dir, ".publish-" + randomUUID());
  const binary = readFileSync(join(dir,"exui"));
  writeFileSync(bin,binary,{flag:"wx",mode:0o700});
  process.on("exit", () => unlinkSync(bin));
  const cmd = (name, args) => execFileSync(name, args, {encoding:"utf8", timeout:10000}).trim();
  const version = cmd(bin, ["--version"]).match(/^exui (\d+\.\d+\.\d+)$/)?.[1];
  assert(version && version.split(".").every(x => Number(x) <= 0xffffffff && String(Number(x)) === x), "Expected stable release x.y.z");
  const arch = cmd("/usr/bin/lipo", ["-archs", bin]);
  assert(["arm64","x86_64"].includes(arch), "Expected a single native architecture");
  cmd("/usr/bin/codesign", ["--verify","--strict",bin]);
  const target = (arch === "arm64" ? "aarch64" : arch) + "-apple-darwin";
  assert(binary.length > 0 && binary.length <= 128*1024*1024, "Unexpected release size");
  const sha256 = createHash("sha256").update(binary).digest("hex");
  const payload = Buffer.from(JSON.stringify({product:"ExUI",version,target,size:binary.length,sha256}));
  const manifest = JSON.stringify({payload:payload.toString("base64"),signature:sign(null,payload,privateKey).toString("base64")});
  mkdirSync(feed, {recursive:true, mode:0o700});
  const asset = join(feed, "exui-" + version + "-" + target);
  if (existsSync(asset)) {
    assert(readFileSync(asset).equals(binary), "Release already exists with different contents. Bump the workspace version.");
  } else {
    write(asset, binary);
  }
  write(join(feed,"latest.json"), manifest);
  console.log("Published signed ExUI " + version + " locally to " + feed);
}
