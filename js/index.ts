// @earendil-works/pi-images: decode an image, fit it into a size turned upright by its EXIF orientation, and encode it
// as PNG or JPEG, in WebAssembly (`pi-images.wasm`, no imports). A job is one instance with its own memory, which only
// grows while it lives: keep a job for a burst of images, then drop it, and the memory goes when it is collected.

/** A width and height in pixels. */
export type ImageSize = { readonly width: number; readonly height: number };

/** A fitted image's upright size, and the upright size of its source. */
export type FittedImage = ImageSize & { readonly from: ImageSize };

/** One instance of the library: decodes, keeps one fitted image, encodes it. */
export type ImageJob = {
	/**
	 * Decodes `bytes` (PNG, JPEG, GIF, WebP or BMP, read from the bytes) to check them, keeping nothing: their size as
	 * stored, or `undefined` when they do not decode.
	 */
	check(bytes: Uint8Array): ImageSize | undefined;
	/**
	 * Decodes `bytes` into the largest size within `maxWidth` x `maxHeight` once turned upright by EXIF `orientation`
	 * (1 to 8; any other value is upright), never larger, and keeps it for `shrink` and the encoders; `undefined` when
	 * they do not decode.
	 */
	fit(bytes: Uint8Array, maxWidth: number, maxHeight: number, orientation: number): FittedImage | undefined;
	/** Scales the kept image down to `size` (at most its size). */
	shrink(size: ImageSize): void;
	/**
	 * The kept image as PNG: a view into the job's memory, valid until the next call on the job; `undefined` when it
	 * cannot be encoded.
	 */
	png(): Uint8Array | undefined;
	/** The kept image as JPEG at `quality` (1 to 100), as `png()` returns it; JPEG's sides end at 65,535 pixels. */
	jpeg(quality: number): Uint8Array | undefined;
	/** Bytes of the job's memory: it only grows, so this is the job's peak. */
	readonly memoryBytes: number;
	/**
	 * Drops the instance. A call that traps (out of memory: the module's ceiling is 512 MiB; a panic) closes the job too
	 * and rethrows; every call on a closed job throws.
	 */
	close(): void;
};

/** The module's exports (`src/lib.rs`). */
type Exports = {
	readonly memory: WebAssembly.Memory;
	alloc(len: number): number;
	dealloc(pointer: number, len: number): void;
	release(): void;
	check(pointer: number, len: number): number;
	fit(pointer: number, len: number, maxWidth: number, maxHeight: number, orientation: number): number;
	shrink(width: number, height: number): void;
	encode_png(): number;
	encode_jpeg(quality: number): number;
	output_ptr(): number;
	source_width(): number;
	source_height(): number;
	image_width(): number;
	image_height(): number;
};

/** Compiles `pi-images.wasm` from its bytes. Cloudflare Workers import it as a compiled module instead. */
export function compileImages(bytes: Uint8Array<ArrayBuffer>): Promise<WebAssembly.Module> {
	return WebAssembly.compile(bytes);
}

/**
 * A new job: a fresh instance of `module`. Asynchronous because browsers refuse to instantiate modules of more than
 * 4 KB synchronously on their main thread.
 */
export async function openImageJob(module: WebAssembly.Module): Promise<ImageJob> {
	const instance = await WebAssembly.instantiate(module, {});
	// The module's exports, as `src/lib.rs` declares them.
	return new Job(instance.exports as unknown as Exports);
}

class Job implements ImageJob {
	#exports: Exports | undefined;
	#memoryBytes: number;

	constructor(exports: Exports) {
		this.#exports = exports;
		this.#memoryBytes = exports.memory.buffer.byteLength;
	}

	get memoryBytes(): number {
		return this.#exports?.memory.buffer.byteLength ?? this.#memoryBytes;
	}

	check(bytes: Uint8Array): ImageSize | undefined {
		return this.#run((x) =>
			this.#withInput(x, bytes, (pointer) =>
				x.check(pointer, bytes.length) === 0 ? { width: x.source_width(), height: x.source_height() } : undefined,
			),
		);
	}

	fit(bytes: Uint8Array, maxWidth: number, maxHeight: number, orientation: number): FittedImage | undefined {
		return this.#run((x) =>
			this.#withInput(x, bytes, (pointer) =>
				x.fit(pointer, bytes.length, maxWidth, maxHeight, orientation) === 0
					? {
							from: { width: x.source_width(), height: x.source_height() },
							width: x.image_width(),
							height: x.image_height(),
						}
					: undefined,
			),
		);
	}

	shrink(size: ImageSize): void {
		this.#run((x) => x.shrink(size.width, size.height));
	}

	png(): Uint8Array | undefined {
		return this.#run((x) => output(x, x.encode_png()));
	}

	jpeg(quality: number): Uint8Array | undefined {
		return this.#run((x) => output(x, x.encode_jpeg(quality)));
	}

	close(): void {
		if (this.#exports !== undefined) this.#memoryBytes = this.#exports.memory.buffer.byteLength;
		this.#exports = undefined;
	}

	/** Runs `work` on the instance; a trap closes the job, since the instance's state is then undefined. */
	#run<T>(work: (exports: Exports) => T): T {
		const exports = this.#exports;
		if (exports === undefined) throw new Error("The image job is closed");
		try {
			return work(exports);
		} catch (error) {
			this.close();
			throw error;
		}
	}

	/** `use` with `bytes` copied into the instance, freed after it returns. */
	#withInput<T>(exports: Exports, bytes: Uint8Array, use: (pointer: number) => T): T {
		// The previous image and encoding go first: the input then reuses their memory instead of growing it.
		exports.release();
		const pointer = exports.alloc(bytes.length);
		// A view made after `alloc`, which may have grown the memory.
		new Uint8Array(exports.memory.buffer, pointer, bytes.length).set(bytes);
		const result = use(pointer);
		// Freed at once: shrinking and encoding never need the input, so they reuse its memory.
		exports.dealloc(pointer, bytes.length);
		return result;
	}
}

/** The encoding of `length` bytes just made, as a view into the instance's memory. */
function output(exports: Exports, length: number): Uint8Array | undefined {
	return length < 0 ? undefined : new Uint8Array(exports.memory.buffer, exports.output_ptr(), length);
}
