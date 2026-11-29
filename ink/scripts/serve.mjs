// Offers the given files (default: the built app) on the laptop's Wi-Fi address, so a computer that can copy to the
// PocketBook over USB can download them. Ctrl+C stops it.
import { createServer } from "node:http";
import { createReadStream, existsSync } from "node:fs";
import { networkInterfaces } from "node:os";
import { basename, resolve } from "node:path";

const PORT = 8765;
const paths = process.argv.slice(2).length ? process.argv.slice(2) : ["target/rado-ink.app"];
const files = new Map(paths.map((p) => [basename(p), resolve(p)]));
for (const [name, path] of files) {
  if (!existsSync(path)) {
    console.error(`${path} doesn't exist${name === "rado-ink.app" ? ": run just build first" : ""}.`);
    process.exit(1);
  }
}
const wifi = Object.entries(networkInterfaces())
  .filter(([name]) => /wi-?fi|wlan|wireless/i.test(name))
  .flatMap(([, addresses]) => addresses)
  .find((a) => a.family === "IPv4" && !a.internal);
if (!wifi) {
  console.error("No Wi-Fi address: connect the laptop to the Wi-Fi the PocketBook uses.");
  process.exit(1);
}

createServer((req, res) => {
  const name = decodeURIComponent(new URL(req.url, "http://x").pathname.slice(1));
  console.log(`${new Date().toLocaleTimeString()}  ${req.socket.remoteAddress}  ${req.method} /${name}`);
  const path = files.get(name);
  if (!path) {
    res.writeHead(name ? 404 : 200, { "content-type": "text/html" });
    return res.end([...files.keys()].map((f) => `<p><a href="/${f}">${f}</a></p>`).join(""));
  }
  res.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": `attachment; filename="${name}"` });
  createReadStream(path).pipe(res);
}).listen(PORT, wifi.address, () => {
  console.log(`Serving on the Wi-Fi address only. Ctrl+C stops it.`);
  for (const name of files.keys()) console.log(`  http://${wifi.address}:${PORT}/${name}`);
});
