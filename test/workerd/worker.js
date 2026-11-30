// A Cloudflare Worker that fits the image in each request's body, as Workers load the library: `pi-images.wasm`
// imported as a compiled module (Workers cannot compile WebAssembly at runtime). `?max=&orientation=` set the fit;
// the answer is `fitDigest` and the job's peak memory as JSON.
import { openImageJob } from "./index.js";
import { fitDigest } from "./outputs.js";
import wasm from "./pi-images.wasm";

export default {
	async fetch(request) {
		const url = new URL(request.url);
		const job = await openImageJob(wasm);
		const bytes = new Uint8Array(await request.arrayBuffer());
		const digest = await fitDigest(
			job,
			bytes,
			Number(url.searchParams.get("max")),
			Number(url.searchParams.get("orientation")),
		);
		const memoryBytes = job.memoryBytes;
		job.close();
		return Response.json({ digest, memoryBytes });
	},
};
