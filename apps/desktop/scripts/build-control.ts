// Generate the browser assets consumed by include_bytes! in tokn-gateway.
// The checked-in files keep Cargo and container builds independent of Node.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { gzipSync, gunzipSync } from "node:zlib";
import { build } from "vite";

const check = process.argv.includes("--check");
const target = new URL("../../gateway-cli/control/", import.meta.url);
const bundle = await build({
  root: fileURLToPath(new URL("../", import.meta.url)),
  base: "/admin/control/",
  mode: "control",
  publicDir: false,
  build: {
    write: false,
    cssCodeSplit: false,
    rollupOptions: {
      output: {
        inlineDynamicImports: true,
        entryFileNames: "app.js",
        assetFileNames: "app.[ext]",
      },
    },
  },
});

if (!("output" in bundle)) throw new Error("Expected one browser bundle");
const expected = new Set(["index.html", "app.css", "app.js"]);
if (!check) mkdirSync(target, { recursive: true });
for (const file of bundle.output) {
  const name = file.fileName;
  if (!expected.delete(name))
    throw new Error(`Unexpected browser asset ${name}`);
  const bytes = Buffer.from(file.type === "chunk" ? file.code : file.source);
  const compress = name !== "index.html";
  const path = new URL(compress ? name + ".gz" : name, target);
  if (check) {
    const stored = readFileSync(path);
    // Different zlib versions may encode the same source differently.
    if (!(compress ? gunzipSync(stored) : stored).equals(bytes)) {
      throw new Error(
        `${name} is stale. Run pnpm build:control in apps/desktop.`,
      );
    }
  } else {
    writeFileSync(path, compress ? gzipSync(bytes, { level: 9 }) : bytes);
  }
}
if (expected.size)
  throw new Error(`Missing assets ${[...expected].join(", ")}`);
