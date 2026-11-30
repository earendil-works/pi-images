// Parity with Photon (the image processor this library sits beside): every fixture decodes to the same colours, CMYK
// included (lossy WebP excepted, below), and a fitted photo's quality, measured as PSNR against Photon's own Lanczos3 resize, is within 1.5 dB of
// Photon's output at the same JPEG quality. Run: npm run build && npm test

import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { PhotonImage, resize, SamplingFilter } from "@silvia-odwyer/photon/photon_rs.js";
import { bytesOf, decoded, fixtures, gridDifferences, job, type Pixels } from "./support.ts";

/**
 * Photon 0.3.3 decodes the lossy WebP fixtures (libwebp's output) to washed-out colours, 60 to 90 levels off the
 * source in every channel, where this library is within 2 of it (`index.test.ts` checks that against the source):
 * Photon is the one off there, so they are not compared.
 */
const PHOTON_MISDECODES = new Set(["webp-lossy.webp", "webp-lossy-alpha.webp", "webp-animated.webp"]);

describe("colours against Photon's decoder", () => {
	for (const fixture of fixtures.filter((each) => each.kind === "image" && !PHOTON_MISDECODES.has(each.file))) {
		it(`${fixture.file}: decodes to Photon's colours`, async () => {
			const reference = decoded(bytesOf(fixture.file));
			// Photon's colours at each block's centre become the expected grid.
			const grid = fixture.grid.map((row, by) =>
				row.map((expected, bx) => {
					const x = fixture.offset[0] + bx * fixture.block + fixture.block / 2;
					const y = fixture.offset[1] + by * fixture.block + fixture.block / 2;
					const at = (y * reference.width + x) * 4;
					const alpha = reference.rgba[at + 3]!;
					// A transparent block's colour is undefined in both.
					return expected[3] === 0 || alpha === 0
						? ([0, 0, 0, 0] as const)
						: ([reference.rgba[at]!, reference.rgba[at + 1]!, reference.rgba[at + 2]!, alpha] as const);
				}),
			);
			const images = await job();
			assert.ok(images.fit(bytesOf(fixture.file), 4000, 4000, 1));
			// Decoders of lossy formats round their colour conversions differently by a few levels.
			const tolerance = fixture.tolerance === 0 ? 0 : 6;
			assert.deepEqual(
				gridDifferences(decoded(images.png()!.slice()), grid, fixture.block, tolerance, fixture.offset),
				[],
			);
		});
	}
});

/** PSNR in dB of the RGB channels of `image` against `reference`, both the same size. */
function psnr(image: Pixels, reference: Pixels): number {
	let squared = 0;
	let count = 0;
	for (let index = 0; index < reference.rgba.length; index += 4) {
		for (let channel = 0; channel < 3; channel++) {
			const difference = image.rgba[index + channel]! - reference.rgba[index + channel]!;
			squared += difference * difference;
			count++;
		}
	}
	return 10 * Math.log10((255 * 255) / (squared / count));
}

describe("quality against Photon", () => {
	for (const file of ["large/photo-3000x2000.png", "large/photo-4000x3000.jpg"]) {
		it(`${file}: fitted to 2000x2000 at JPEG 80, within 1.5 dB of Photon's PSNR against a Lanczos3 reference`, async () => {
			const bytes = bytesOf(file);
			const images = await job();
			const fitted = images.fit(bytes, 2000, 2000, 1)!;
			const ours = images.jpeg(80)!.slice();
			const source = PhotonImage.new_from_byteslice(bytes);
			const resized = resize(source, fitted.width, fitted.height, SamplingFilter.Lanczos3);
			const reference: Pixels = { width: fitted.width, height: fitted.height, rgba: resized.get_raw_pixels() };
			const photons = resized.get_bytes_jpeg(80);
			source.free();
			resized.free();
			const ourPsnr = psnr(decoded(ours), reference);
			const photonPsnr = psnr(decoded(photons), reference);
			console.log(
				`${file}: ours ${ourPsnr.toFixed(2)} dB, ${ours.length} bytes; Photon ${photonPsnr.toFixed(2)} dB, ${photons.length} bytes`,
			);
			assert.ok(ourPsnr >= photonPsnr - 1.5, `${ourPsnr} against ${photonPsnr}`);
		});
	}
});
