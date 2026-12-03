// Intl has no exemplar-city API, so the names come from CLDR's published JSON.
// Run from apps/desktop: node scripts/zone-cities.mjs
// For a new CLDR release, take INTEGRITY from `npm view cldr-dates-full@<version> dist.integrity`.
import { createHash } from "node:crypto";
import { writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { gunzipSync } from "node:zlib";

const VERSION = "49.0.0";
const INTEGRITY = "sha512-nnyd2GGvLn83o2wG1PG8yF6SNGGdIWn6csvuZVHir+QEhu41+5YfOVSUQcBWNBo407nMvBlCFAT0YrSDSXPZfg==";
const TARBALL = `https://registry.npmjs.org/cldr-dates-full/-/cldr-dates-full-${VERSION}.tgz`;
const ENTRY = "package/main/fr/timeZoneNames.json";
const OUT = new URL("../src/shared/i18n/zone-cities.fr.json", import.meta.url);

export function checkIntegrity(bytes, integrity) {
  const actual = `sha512-${createHash("sha512").update(bytes).digest("base64")}`;
  if (actual !== integrity) throw new Error(`the tarball's hash ${actual} is not the pinned ${integrity}`);
}

/** The bytes of one file in an uncompressed tar archive (ustar headers, 512-byte blocks). */
export function tarEntry(tar, name) {
  for (let at = 0; at + 512 <= tar.length; ) {
    const header = tar.subarray(at, at + 512);
    if (header.every((byte) => byte === 0)) break;
    const field = (start, length) =>
      header
        .subarray(start, start + length)
        .toString("latin1")
        .replace(/\0[\s\S]*$/, "");
    const prefix = field(345, 155);
    const path = prefix ? `${prefix}/${field(0, 100)}` : field(0, 100);
    const size = Number.parseInt(field(124, 12).trim() || "0", 8);
    if (path === name) return tar.subarray(at + 512, at + 512 + size);
    at += 512 + Math.ceil(size / 512) * 512;
  }
  throw new Error(`${name} is not in the archive`);
}

export function frenchCities(timeZoneNames) {
  const cities = {};
  const walk = (node, path) => {
    const zone = path.join("/");
    const english = path.at(-1)?.replaceAll("_", " ");
    // Etc/Unknown is CLDR's placeholder, not a place.
    if (typeof node.exemplarCity === "string" && node.exemplarCity !== english && !zone.startsWith("Etc/")) {
      cities[zone] = node.exemplarCity;
    }
    for (const [key, child] of Object.entries(node)) {
      if (child !== null && typeof child === "object") walk(child, [...path, key]);
    }
  };
  walk(timeZoneNames.main.fr.dates.timeZoneNames.zone, []);
  return Object.fromEntries(Object.entries(cities).sort(([a], [b]) => (a < b ? -1 : 1)));
}

async function main() {
  const response = await fetch(TARBALL);
  if (!response.ok) throw new Error(`${TARBALL}: HTTP ${response.status}`);
  const tarball = Buffer.from(await response.arrayBuffer());
  checkIntegrity(tarball, INTEGRITY);
  const tar = gunzipSync(tarball);
  const read = (name) => JSON.parse(tarEntry(tar, name).toString("utf8"));
  const names = read(ENTRY);
  const file = {
    cldr: read("package/package.json").cldrVersion,
    source: `cldr-dates-full@${VERSION} ${ENTRY.replace("package/", "")}, exemplarCity`,
    generatedBy: "node scripts/zone-cities.mjs, run from apps/desktop",
    cities: frenchCities(names),
  };
  writeFileSync(OUT, `${JSON.stringify(file, null, 2)}\n`);
  console.log(`${Object.keys(file.cities).length} French city names from CLDR ${file.cldr} to ${fileURLToPath(OUT)}`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();
