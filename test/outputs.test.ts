// The library's outputs against the committed digests (test/digests.json, scripts/digests.ts): the same bytes on every
// Node version CI runs, and the values workerd and a browser are compared with.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { it } from "node:test";
import { cases, fitDigest } from "./outputs.js";
import { bytesOf, fixtures, job } from "./support.ts";

it("gives the committed digest for every case", async () => {
	const expected = JSON.parse(readFileSync(new URL("digests.json", import.meta.url), "utf8")) as {
		file: string;
		max: number;
		orientation: number;
		digest: unknown;
	}[];
	const seen = [];
	for (const { file, max, orientation } of cases(fixtures)) {
		seen.push({ file, max, orientation, digest: await fitDigest(await job(), bytesOf(file), max, orientation) });
	}
	assert.deepEqual(seen, expected);
});
