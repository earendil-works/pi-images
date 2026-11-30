// The library through its package API (`js/index.ts` built into `dist/`, `pi-images.wasm`), one describe per
// mechanism: every fixture decoded, checked and fitted; orientations; scaling; refusals; traps and the memory ceiling;
// peak memory per large fixture; a job reused for several images. Run: npm run build && npm test

import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { ImageJob } from "@earendil-works/pi-images";
import { bytesOf, decoded, type Fixture, fixtures, gridDifferences, job, upright } from "./support.ts";

const images = fixtures.filter((fixture) => fixture.kind === "image");

/** The image fixture named `file`. */
function fixtureNamed(file: string): Fixture {
	return images.find((fixture) => fixture.file === file)!;
}

/** The kept image as PNG, decoded by Photon. */
function keptPixels(images: ImageJob) {
	return decoded(images.png()!.slice());
}

describe("every fixture", () => {
	for (const fixture of images) {
		it(`${fixture.file}: checks to its stored size, and fits unscaled to its grid`, async () => {
			const images = await job();
			const bytes = bytesOf(fixture.file);
			assert.deepEqual(images.check(bytes), { width: fixture.width, height: fixture.height });
			const fitted = images.fit(bytes, 4000, 4000, 1);
			const size = { width: fixture.width, height: fixture.height };
			assert.deepEqual(fitted, { from: size, ...size });
			assert.deepEqual(
				gridDifferences(keptPixels(images), fixture.grid, fixture.block, fixture.tolerance, fixture.offset),
				[],
			);
		});
	}
});

describe("scaling", () => {
	for (const fixture of images.filter((each) => each.offset[0] === 0)) {
		it(`${fixture.file}: halves into the limits by area averaging`, async () => {
			const images = await job();
			const fitted = images.fit(bytesOf(fixture.file), fixture.width / 2, 4000, 1);
			assert.deepEqual(fitted, {
				from: { width: fixture.width, height: fixture.height },
				width: fixture.width / 2,
				height: fixture.height / 2,
			});
			assert.deepEqual(gridDifferences(keptPixels(images), fixture.grid, fixture.block / 2, fixture.tolerance), []);
		});
	}

	it("keeps the aspect with rounding, at least one pixel per side", async () => {
		const images = await job();
		const bytes = bytesOf("png-rgb.png");
		assert.deepEqual(images.fit(bytes, 7, 7, 1), { from: { width: 48, height: 32 }, width: 7, height: 5 });
		assert.deepEqual(images.fit(bytes, 1, 1, 1), { from: { width: 48, height: 32 }, width: 1, height: 1 });
		assert.deepEqual(images.fit(bytes, 30, 2, 1), { from: { width: 48, height: 32 }, width: 3, height: 2 });
	});

	it("shrinks the kept image by area averaging", async () => {
		const images = await job();
		images.fit(bytesOf("png-rgb.png"), 4000, 4000, 1);
		images.shrink({ width: 24, height: 16 });
		const half = keptPixels(images);
		assert.deepEqual([half.width, half.height], [24, 16]);
		const grid = fixtures.find((fixture) => fixture.file === "png-rgb.png")!.grid;
		assert.deepEqual(gridDifferences(half, grid, 8, 0), []);
		images.shrink({ width: 3, height: 2 });
		assert.deepEqual(gridDifferences(keptPixels(images), grid, 1, 0), []);
	});

	it("decodes a large JPEG at a reduced size and lands exactly on the target", async () => {
		const images = await job();
		const fitted = images.fit(bytesOf("large/photo-4000x3000.jpg"), 2000, 2000, 1);
		assert.deepEqual(fitted, { from: { width: 4000, height: 3000 }, width: 2000, height: 1500 });
		// One pixel above a DCT scale's size on one side still gets both sides.
		assert.deepEqual(images.fit(bytesOf("large/photo-4000x3000.jpg"), 1001, 2000, 1), {
			from: { width: 4000, height: 3000 },
			width: 1001,
			height: 751,
		});
	});
});

describe("orientation", () => {
	const turned = [
		"png-rgb.png",
		"png-rgba.png",
		"jpeg-baseline.jpg",
		"gif-static.gif",
		"webp-lossy.webp",
		"bmp-24.bmp",
	];
	for (const file of turned) {
		const fixture = images.find((each) => each.file === file)!;
		for (let orientation = 1; orientation <= 8; orientation++) {
			it(`${file}: turns orientation ${orientation} upright, unscaled and scaled`, async () => {
				const images = await job();
				const expected = upright(fixture.grid, orientation);
				const swap = orientation >= 5;
				const from = swap
					? { width: fixture.height, height: fixture.width }
					: { width: fixture.width, height: fixture.height };
				assert.deepEqual(images.fit(bytesOf(file), 4000, 4000, orientation), { from, ...from });
				assert.deepEqual(gridDifferences(keptPixels(images), expected, fixture.block, fixture.tolerance), []);
				// The limits apply to the upright image.
				const half = { width: from.width / 2, height: from.height / 2 };
				assert.deepEqual(images.fit(bytesOf(file), half.width, half.height, orientation), { from, ...half });
				assert.deepEqual(gridDifferences(keptPixels(images), expected, fixture.block / 2, fixture.tolerance), []);
			});
		}
	}
});

describe("refusals", () => {
	it("refuses empty bytes, other bytes, and a wrong signature", async () => {
		const images = await job();
		for (const bytes of [new Uint8Array(0), new TextEncoder().encode("not an image"), new Uint8Array([0xff, 0xd8])]) {
			assert.equal(images.check(bytes), undefined);
			assert.equal(images.fit(bytes, 100, 100, 1), undefined);
		}
	});

	for (const fixture of images) {
		it(`${fixture.file}: refuses it cut short, and the job goes on`, async () => {
			const images = await job();
			const bytes = bytesOf(fixture.file);
			for (const length of [8, 24, Math.floor(bytes.length / 2)]) {
				const cut = bytes.slice(0, length);
				assert.equal(images.check(cut), undefined, `check of ${length} bytes`);
				assert.equal(images.fit(cut, 4000, 4000, 1), undefined, `fit of ${length} bytes`);
			}
			assert.deepEqual(images.check(bytes), { width: fixture.width, height: fixture.height });
		});
	}

	it("gives no JPEG for a side past 65,535 pixels, and a PNG", async () => {
		const images = await job();
		assert.deepEqual(images.fit(bytesOf("large/wide-70000x1.png"), 100_000, 100, 1), {
			from: { width: 70_000, height: 1 },
			width: 70_000,
			height: 1,
		});
		assert.equal(images.jpeg(80), undefined);
		assert.ok(images.png());
	});
});

describe("traps and the memory ceiling", () => {
	const bomb = fixtures.find((fixture) => fixture.kind === "bomb")!;

	it("traps on an image past the 512 MiB ceiling, closes the job, and a new job works", async () => {
		const images = await job();
		// Its header decodes; its 16000x16000 canvas (1 GB) does not fit.
		assert.deepEqual(images.check(bytesOf(bomb.file)), { width: 16000, height: 16000 });
		assert.throws(() => images.fit(bytesOf(bomb.file), 2000, 2000, 1), WebAssembly.RuntimeError);
		assert.throws(() => images.check(bytesOf("png-rgb.png")), /The image job is closed/);
		assert.ok(images.memoryBytes <= 512 * 1024 * 1024);
		const next = await job();
		assert.deepEqual(next.check(bytesOf("png-rgb.png")), { width: 48, height: 32 });
	});

	it("decodes an 8192x8192 image whole well within the ceiling", async () => {
		const images = await job();
		const fitted = images.fit(bytesOf("large/gradient-8192x8192-interlaced.png"), 2000, 2000, 1);
		assert.deepEqual(fitted, { from: { width: 8192, height: 8192 }, width: 2000, height: 2000 });
		assert.ok(images.png() !== undefined);
		const mib = images.memoryBytes / 1024 / 1024;
		console.log(`8192x8192 interlaced PNG: peak ${mib.toFixed(1)} MiB`);
		assert.ok(mib < 300, `${mib} MiB`);
	});
});

/**
 * Peak memory bounds per large fixture, fitted to 2000x2000 and encoded as JPEG and PNG: measured plus about 10%.
 * A progressive JPEG keeps every DCT coefficient while it decodes; a lossless WebP without alpha decodes whole, through
 * an RGBA scratch buffer of `image-webp`'s beside the RGB output.
 */
const PEAKS: readonly { readonly file: string; readonly mib: number }[] = [
	{ file: "large/photo-4000x3000.jpg", mib: 20 },
	{ file: "large/photo-4000x3000-progressive.jpg", mib: 58 },
	{ file: "large/photo-3000x2000.png", mib: 18 },
	{ file: "large/screen-3000x2000.png", mib: 13 },
	{ file: "large/photo-4000x3000.webp", mib: 101 },
];

describe("peak memory", () => {
	for (const { file, mib } of PEAKS) {
		it(`${file}: at most ${mib} MiB`, async () => {
			const images = await job();
			assert.ok(images.fit(bytesOf(file), 2000, 2000, 1));
			assert.ok(images.jpeg(80));
			assert.ok(images.png());
			const peak = images.memoryBytes / 1024 / 1024;
			console.log(`${file}: peak ${peak.toFixed(1)} MiB`);
			assert.ok(peak <= mib, `${peak.toFixed(1)} MiB`);
		});
	}
});

describe("a job for several images", () => {
	it("gives the same results as fresh jobs", async () => {
		const shared = await job();
		for (const file of [
			"large/photo-4000x3000.jpg",
			"png-rgba.png",
			"large/photo-3000x2000.png",
			"webp-lossy.webp",
		]) {
			const fresh = await job();
			fresh.fit(bytesOf(file), 2000, 2000, 1);
			const alone = fresh.png()!.slice();
			assert.ok(shared.fit(bytesOf(file), 2000, 2000, 1));
			assert.deepEqual(shared.png()!.slice(), alone);
		}
	});

	it("stays within 1 MiB of the largest single image's peak over a burst, its previous image freed first", async () => {
		// Each image's peak in a fresh job, against one job doing them all in a row, twice over: the previous image and
		// encoding are freed before the next input is allocated, so the allocator reuses their memory.
		const files = [
			"large/photo-4000x3000.jpg",
			"large/photo-3000x2000.png",
			"large/screen-3000x2000.png",
			"large/photo-4000x3000-progressive.jpg",
			"large/photo-4000x3000.jpg",
			"large/photo-3000x2000.png",
		];
		const run = (images: ImageJob, file: string) => {
			images.fit(bytesOf(file), 2000, 2000, 1);
			return file.endsWith(".jpg") ? images.jpeg(80) : images.png();
		};
		let largest = 0;
		for (const file of files) {
			const fresh = await job();
			run(fresh, file);
			largest = Math.max(largest, fresh.memoryBytes);
		}
		const shared = await job();
		for (const file of [...files, ...files]) run(shared, file);
		const over = (shared.memoryBytes - largest) / 1024 / 1024;
		console.log(
			`a burst of ${files.length * 2}: ${(shared.memoryBytes / 1024 / 1024).toFixed(1)} MiB, ${over.toFixed(1)} over the largest single`,
		);
		assert.ok(over <= 1, `${over} MiB over`);
	});

	it("checks without keeping an image, and fits again after a check", async () => {
		const images = await job();
		const small = (fixture: Fixture) => bytesOf(fixture.file);
		assert.ok(images.fit(small(fixtures[0]!), 4000, 4000, 1));
		assert.ok(images.check(small(fixtures[1]!)));
		assert.ok(images.fit(small(fixtures[1]!), 4000, 4000, 1));
		assert.ok(images.jpeg(80));
	});

	it("keeps no image from before a fit that fails", async () => {
		const images = await job();
		assert.ok(images.fit(bytesOf("png-rgb.png"), 4000, 4000, 1));
		assert.equal(images.fit(new Uint8Array([1, 2, 3]), 4000, 4000, 1), undefined);
		// Encoding needs a fitted image: the earlier one is gone, so the call traps.
		assert.throws(() => images.png(), WebAssembly.RuntimeError);
	});

	it("treats an orientation outside 1 to 8 as upright, in its size and its pixels", async () => {
		const images = await job();
		const fixture = fixtureNamed("png-rgb.png");
		for (const orientation of [0, 9, 255]) {
			assert.deepEqual(images.fit(bytesOf(fixture.file), 4000, 4000, orientation), {
				from: { width: 48, height: 32 },
				width: 48,
				height: 32,
			});
			assert.deepEqual(gridDifferences(keptPixels(images), fixture.grid, fixture.block, 0), []);
		}
	});

	it("throws on every call once closed", async () => {
		const images = await job();
		images.close();
		assert.throws(() => images.check(bytesOf("png-rgb.png")), /closed/);
		assert.throws(() => images.png(), /closed/);
		assert.ok(images.memoryBytes > 0);
	});
});
