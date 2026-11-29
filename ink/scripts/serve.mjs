// Offers the given files on the laptop's Wi-Fi address, so a computer that can copy to the PocketBook over USB can
// download them: node scripts/serve.mjs "<rado-ink.app>" "<rado.cfg>". Ctrl+C stops it.
import { createServer } from "node:http";
import { createReadStream, statSync } from "node:fs";
import { networkInterfaces } from "node:os";
import { basename, resolve } from "node:path";
import { pipeline } from "node:stream";

const PORT = 8765;
const fail = (message) => {
  console.error(message);
  process.exit(1);
};
const paths = process.argv.slice(2).map((p) => resolve(p));
if (!paths.length) fail('Usage: node scripts/serve.mjs "<file>" ["<file>" ...]');
const files = new Map();
for (const path of paths) {
  if (!statSync(path, { throwIfNoEntry: false })?.isFile()) fail(`${path} is not a file.`);
  if (files.has(basename(path))) fail(`Two files are named ${basename(path)}.`);
  files.set(basename(path), path);
}
// Like Rado's own listener, a link-local address is no Wi-Fi connection.
const wifi = Object.entries(networkInterfaces())
  .filter(([name]) => /wi-?fi|wlan|wireless/i.test(name))
  .flatMap(([, addresses]) => addresses)
  .find((a) => a.family === "IPv4" && !a.internal && !a.address.startsWith("169.254."));
if (!wifi) fail("No Wi-Fi address: connect the laptop to the Wi-Fi the PocketBook uses.");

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
  res.writeHead(200, { "content-type": "application/octet-stream" });
  pipeline(createReadStream(path), res, () => {});
})
  .on("error", (e) => fail(`Can't serve on ${wifi.address}:${PORT}: ${e.message}`))
  .listen(PORT, wifi.address, () => {
    console.log("Serving on the Wi-Fi address only. Ctrl+C stops it.");
    for (const name of files.keys()) console.log(`  http://${wifi.address}:${PORT}/${encodeURIComponent(name)}`);
  });
