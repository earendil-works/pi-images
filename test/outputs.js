// What a fit gives, comparable across runtimes (Node, workerd, a browser): the sizes, and the SHA-256 of the PNG and
// of the JPEG at quality 80. Plain JavaScript, so workerd and the browser page load it as it is.

/** The cases compared: each small image fixture unscaled, scaled into 16x16, and turned by orientation 6. */
export function cases(fixtures) {
	return fixtures
		.filter((fixture) => fixture.kind === "image")
		.flatMap((fixture) => [
			{ file: fixture.file, max: 4000, orientation: 1 },
			{ file: fixture.file, max: 16, orientation: 1 },
			{ file: fixture.file, max: 4000, orientation: 6 },
		]);
}

/** The digest of fitting `bytes` into `max` x `max` under `orientation` with `job`; `null` when they do not decode. */
export async function fitDigest(job, bytes, max, orientation) {
	const fitted = job.fit(bytes, max, max, orientation);
	if (fitted === undefined) return null;
	// Each view is copied before the next call, which may move the instance's memory.
	const png = job.png().slice();
	const jpeg = job.jpeg(80).slice();
	return { fitted, png: await sha256(png), jpeg: await sha256(jpeg) };
}

async function sha256(bytes) {
	const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", bytes));
	return Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
}
