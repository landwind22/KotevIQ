import { createHash } from "node:crypto";
import { describe, expect, it } from "vitest";
import { checkIntegrity, frenchCities, tarEntry } from "./zone-cities.mjs";

function tar(files) {
  const blocks = [];
  for (const [name, text] of Object.entries(files)) {
    const body = Buffer.from(text);
    const header = Buffer.alloc(512);
    header.write(name, 0, "latin1");
    header.write(`${body.length.toString(8).padStart(11, "0")}\0`, 124, "latin1");
    blocks.push(header, body, Buffer.alloc((512 - (body.length % 512)) % 512));
  }
  return Buffer.concat([...blocks, Buffer.alloc(1024)]);
}

describe("the French zone-city generator", () => {
  it("reads one file out of the tarball", () => {
    const archive = tar({ "package/package.json": "{}", "package/main/fr/timeZoneNames.json": '{"zone":1}' });
    expect(tarEntry(archive, "package/main/fr/timeZoneNames.json").toString()).toBe('{"zone":1}');
    expect(() => tarEntry(archive, "package/main/en/timeZoneNames.json")).toThrow("is not in the archive");
  });

  it("refuses a tarball whose hash is not the pinned one", () => {
    const pinned = `sha512-${createHash("sha512").update("cldr").digest("base64")}`;
    expect(() => checkIntegrity(Buffer.from("cldr"), pinned)).not.toThrow();
    expect(() => checkIntegrity(Buffer.from("cldR"), pinned)).toThrow("is not the pinned");
  });

  it("keeps only the French names that the zone ID does not already spell", () => {
    const zone = {
      Europe: { London: { exemplarCity: "Londres" }, Paris: { exemplarCity: "Paris" } },
      America: { New_York: { exemplarCity: "New York" }, Argentina: { Tucuman: { exemplarCity: "Tucumán" } } },
      Etc: { Unknown: { exemplarCity: "ville inconnue" } },
    };
    expect(frenchCities({ main: { fr: { dates: { timeZoneNames: { zone } } } } })).toEqual({
      "America/Argentina/Tucuman": "Tucumán",
      "Europe/London": "Londres",
    });
  });
});
