// Writes test/digests.json: what each case of test/outputs.js gives (sizes, SHA-256 of the PNG and the JPEG), so the
// Node tests on every Node version, workerd and a browser compare against the same committed values. Rerun only when
// the library's output changes on purpose, and review the diff. Run: npm run build && node scripts/digests.ts

import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { compileImages, openImageJob } from "@earendil-works/pi-images";
import { cases, fitDigest } from "../test/outputs.js";

const fixtures = new URL("../fixtures/", import.meta.url);
const module = await compileImages(
	readFileSync(fileURLToPath(import.meta.resolve("@earendil-works/pi-images/pi-images.wasm"))),
);
const digests = [];
for (const { file, max, orientation } of cases(JSON.parse(readFileSync(new URL("fixtures.json", fixtures), "utf8")))) {
	const bytes = new Uint8Array(readFileSync(new URL(file, fixtures)));
	digests.push({
		file,
		max,
		orientation,
		digest: await fitDigest(await openImageJob(module), bytes, max, orientation),
	});
}
writeFileSync(new URL("../test/digests.json", import.meta.url), `${JSON.stringify(digests, null, "\t")}\n`);
console.log(`test/digests.json: ${digests.length} cases`);
