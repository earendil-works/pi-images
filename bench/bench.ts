// Time, peak memory and output size of fitting the large fixtures into 2000x2000, against Photon 0.3.3. Each
// (library, fixture) runs in a fresh process with this process's Node flags (pass a session worker's, such as
// `--liftoff-only`), since WebAssembly memory never shrinks: the job's or Photon's memory after the run is its peak.
// pi-images: a fresh job, `fit`, then the encoding Durable's loop tries first (JPEG at 80 for a JPEG, else PNG).
// Photon: decode, Lanczos3 resize, the same encoding. Times are medians of the runs after a first, cold one. Then the
// small fixtures checked only, as an image returned as it is: a fresh job's `check`, against Photon's decode.
// Run: npm run build && npm run fixtures && node --expose-gc bench/bench.ts [runs]

import { execFileSync } from "node:child_process";
import { readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { compileImages, openImageJob } from "@earendil-works/pi-images";
import { initSync, PhotonImage, resize, SamplingFilter } from "@silvia-odwyer/photon/photon_rs.js";

const FIXTURES = [
	"large/photo-4000x3000.jpg",
	"large/photo-4000x3000-progressive.jpg",
	"large/photo-3000x2000.png",
	"large/screen-3000x2000.png",
	"large/photo-4000x3000.webp",
	"large/photo-300x200.jpg",
	"large/photo-300x200.png",
];
const LIMIT = 2000;
/** Fixtures also measured as an image returned as it is: decoded to check it, nothing encoded. */
const CHECKED = ["large/photo-300x200.jpg", "large/photo-300x200.png"];

type Row = { cold: number; median: number; mib: number; bytes: number };

const [mode, library, file, runs] = process.argv.slice(2);
if (mode === "--one") {
	console.log(JSON.stringify(await one(library!, file!, Number(runs))));
} else {
	await all(Number(mode ?? 10));
}

async function all(runs: number): Promise<void> {
	const wasm = fileURLToPath(import.meta.resolve("@earendil-works/pi-images/pi-images.wasm"));
	console.log(
		`node ${process.version} ${process.execArgv.join(" ")}; pi-images.wasm ${statSync(wasm).size} bytes; ${runs} runs`,
	);
	console.log(
		"| fixture | pi-images ms (cold) | pi-images peak MiB | bytes | Photon ms (cold) | Photon peak MiB | bytes |",
	);
	console.log("| --- | --- | --- | --- | --- | --- | --- |");
	for (const fixture of [...FIXTURES, ...CHECKED.map((file) => `check:${file}`)]) {
		const row = (library: string): Row =>
			JSON.parse(
				execFileSync(
					process.execPath,
					[...process.execArgv, fileURLToPath(import.meta.url), "--one", library, fixture, String(runs)],
					{
						encoding: "utf8",
						timeout: 600_000,
					},
				),
			);
		const ours = row("pi-images");
		const photon = row("photon");
		console.log(
			`| ${fixture} | ${ours.median.toFixed(0)} (${ours.cold.toFixed(0)}) | ${ours.mib.toFixed(1)} | ${ours.bytes} | ${photon.median.toFixed(0)} (${photon.cold.toFixed(0)}) | ${photon.mib.toFixed(1)} | ${photon.bytes} |`,
		);
	}
}

/** `runs` preparations of `file` by `library` in this process. */
async function one(library: string, fixture: string, runs: number): Promise<Row> {
	const checkOnly = fixture.startsWith("check:");
	const file = checkOnly ? fixture.slice("check:".length) : fixture;
	const bytes = new Uint8Array(readFileSync(new URL(`../fixtures/${file}`, import.meta.url)));
	const jpeg = file.endsWith(".jpg");
	const times: number[] = [];
	let peak = 0;
	let size = 0;
	if (library === "pi-images") {
		const module = await compileImages(
			readFileSync(fileURLToPath(import.meta.resolve("@earendil-works/pi-images/pi-images.wasm"))),
		);
		for (let run = 0; run < runs; run++) {
			const start = performance.now();
			const job = await openImageJob(module);
			if (checkOnly) {
				job.check(bytes);
				size = bytes.length;
			} else {
				job.fit(bytes, LIMIT, LIMIT, 1);
				size = (jpeg ? job.jpeg(80) : job.png())!.length;
			}
			times.push(performance.now() - start);
			peak = Math.max(peak, job.memoryBytes);
			job.close();
		}
	} else {
		const photon = initSync({
			module: readFileSync(createRequire(import.meta.url).resolve("@silvia-odwyer/photon/photon_rs_bg.wasm")),
		});
		for (let run = 0; run < runs; run++) {
			const start = performance.now();
			const image = PhotonImage.new_from_byteslice(bytes);
			if (checkOnly) {
				size = bytes.length;
				times.push(performance.now() - start);
				image.free();
				continue;
			}
			const scale = Math.min(1, LIMIT / image.get_width(), LIMIT / image.get_height());
			const width = Math.max(1, Math.round(image.get_width() * scale));
			const height = Math.max(1, Math.round(image.get_height() * scale));
			const resized = scale === 1 ? image : resize(image, width, height, SamplingFilter.Lanczos3);
			size = (jpeg ? resized.get_bytes_jpeg(80) : resized.get_bytes()).length;
			times.push(performance.now() - start);
			if (resized !== image) resized.free();
			image.free();
		}
		peak = photon.memory.buffer.byteLength;
	}
	const [cold, ...warm] = times;
	warm.sort((a, b) => a - b);
	return { cold: cold!, median: warm[Math.floor(warm.length / 2)] ?? cold!, mib: peak / 1024 / 1024, bytes: size };
}
