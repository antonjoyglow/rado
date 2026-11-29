// Offers the given files (default: the built app) on the laptop's Wi-Fi address, so a computer that can copy to the
// PocketBook over USB can download them. Ctrl+C stops it.
import { createServer } from "node:http";
import { createReadStream, statSync } from "node:fs";
import { networkInterfaces } from "node:os";
import { basename, resolve } from "node:path";

const PORT = 8765;
const args = process.argv.slice(2);
const paths = args.length ? args.map((p) => resolve(p)) : [resolve(import.meta.dirname, "../target/rado-ink.app")];
for (const path of paths) {
  if (!statSync(path, { throwIfNoEntry: false })?.isFile()) {
    console.error(`${path} is not a file${args.length ? "" : ": run just build first"}.`);
    process.exit(1);
  }
}
const files = new Map(paths.map((p) => [basename(p), p]));
const wifi = Object.entries(networkInterfaces())
  .filter(([name]) => /wi-?fi|wlan|wireless/i.test(name))
  .flatMap(([, addresses]) => addresses)
  .find((a) => a.family === "IPv4" && !a.internal);
if (!wifi) {
  console.error("No Wi-Fi address: connect the laptop to the Wi-Fi the PocketBook uses.");
  process.exit(1);
}

createServer((req, res) => {
  console.log(`${new Date().toLocaleTimeString()}  ${req.socket.remoteAddress}  ${req.method} ${req.url}`);
  let path;
  try {
    path = files.get(decodeURIComponent(new URL(req.url, "http://x").pathname.slice(1)));
  } catch {
    // A malformed escape: answered like an unknown file.
  }
  if (!path) {
    res.writeHead(404);
    return res.end();
  }
  res.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": `attachment; filename="${basename(path)}"` });
  createReadStream(path).on("error", () => res.destroy()).pipe(res);
}).listen(PORT, wifi.address, () => {
  console.log("Serving on the Wi-Fi address only. Ctrl+C stops it.");
  for (const name of files.keys()) console.log(`  http://${wifi.address}:${PORT}/${name}`);
});
