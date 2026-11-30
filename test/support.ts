// What the tests share: the compiled module, the fixtures and their manifest (`fixtures/fixtures.json`, written by
// `fixtures/generate`), Photon as the reference decoder of what the library encodes, and the block grids each EXIF
// orientation shows.

import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { compileImages, type ImageJob, openImageJob } from "@earendil-works/pi-images";
import { initSync, PhotonImage } from "@silvia-odwyer/photon/photon_rs.js";

export type Rgba = readonly [number, number, number, number];

/** One fixture as the manifest describes it. */
export type Fixture = {
	readonly file: string;
	readonly format: "png" | "jpeg" | "gif" | "webp" | "bmp";
	readonly width: number;
	readonly height: number;
	/** Pixels per block of the grid. */
	readonly block: number;
	/** Where the grid starts in the image. */
	readonly offset: readonly [number, number];
	/** How far a lossy format may stray per channel. */
	readonly tolerance: number;
	/** `bomb`: needs more than the memory ceiling. */
	readonly kind: "image" | "bomb";
	/** Rows of blocks, RGBA; alpha 0 is transparent, whose colour is undefined. */
	readonly grid: readonly (readonly Rgba[])[];
};

/** The package's `pi-images.wasm`, as an install resolves it. */
export const WASM_PATH = fileURLToPath(import.meta.resolve("@earendil-works/pi-images/pi-images.wasm"));

export const module = await compileImages(readFileSync(WASM_PATH));

/** The fixtures directory. */
export const FIXTURES = new URL("../fixtures/", import.meta.url);

export const fixtures: readonly Fixture[] = JSON.parse(readFileSync(new URL("fixtures.json", FIXTURES), "utf8"));

/** The bytes of a fixture, small (`fixtures/`) or large (`fixtures/large/`). */
export function bytesOf(file: string): Uint8Array {
	return new Uint8Array(readFileSync(new URL(file, FIXTURES)));
}

/** A fresh job. */
export function job(): Promise<ImageJob> {
	return openImageJob(module);
}

initSync({ module: readFileSync(createRequire(import.meta.url).resolve("@silvia-odwyer/photon/photon_rs_bg.wasm")) });

/** A decoded image: RGBA pixels. */
export type Pixels = { readonly width: number; readonly height: number; readonly rgba: Uint8Array };

/** `bytes` decoded by Photon. */
export function decoded(bytes: Uint8Array): Pixels {
	const image = PhotonImage.new_from_byteslice(bytes);
	try {
		return { width: image.get_width(), height: image.get_height(), rgba: image.get_raw_pixels() };
	} finally {
		image.free();
	}
}

/** The pixel at (`x`, `y`). */
export function pixelAt(image: Pixels, x: number, y: number): Rgba {
	const at = (y * image.width + x) * 4;
	return [image.rgba[at]!, image.rgba[at + 1]!, image.rgba[at + 2]!, image.rgba[at + 3]!];
}

/**
 * Where `image` differs from `grid` at the centre of each `block`-pixel block starting at `offset`, beyond
 * `tolerance` per channel; a transparent block only needs alpha 0. Empty when it matches.
 */
export function gridDifferences(
	image: Pixels,
	grid: readonly (readonly Rgba[])[],
	block: number,
	tolerance: number,
	offset: readonly [number, number] = [0, 0],
): string[] {
	const differences: string[] = [];
	for (const [by, row] of grid.entries()) {
		for (const [bx, expected] of row.entries()) {
			const x = offset[0] + bx * block + Math.floor(block / 2);
			const y = offset[1] + by * block + Math.floor(block / 2);
			const seen = pixelAt(image, x, y);
			const off =
				expected[3] === 0
					? seen[3] !== 0
					: seen.some((value, channel) => Math.abs(value - expected[channel]!) > tolerance);
			if (off) differences.push(`block ${bx},${by}: expected ${expected.join(",")}, saw ${seen.join(",")}`);
		}
	}
	return differences;
}

/** `grid` mirrored left to right. */
function mirror<T>(grid: readonly (readonly T[])[]): T[][] {
	return grid.map((row) => [...row].reverse());
}

/** `grid` turned a quarter clockwise: the left column, read bottom to top, becomes the top row. */
function turn<T>(grid: readonly (readonly T[])[]): T[][] {
	return grid[0]!.map((_, x) => grid.map((row) => row[x]!).reverse());
}

/** What a stored `grid` shows upright under EXIF `orientation`, from its definition: mirror, then turn clockwise. */
export function upright<T>(grid: readonly (readonly T[])[], orientation: number): T[][] {
	switch (orientation) {
		case 2:
			return mirror(grid);
		case 3:
			return turn(turn(grid));
		case 4:
			return turn(turn(mirror(grid)));
		case 5:
			return turn(turn(turn(mirror(grid))));
		case 6:
			return turn(grid);
		case 7:
			return turn(mirror(grid));
		case 8:
			return turn(turn(turn(grid)));
		default:
			return grid.map((row) => [...row]);
	}
}
