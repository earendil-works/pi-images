# @earendil-works/pi-images

Decode an image, fit it into a size, turn it upright by its EXIF orientation, and encode it as PNG or JPEG, in
WebAssembly. One `.wasm` file with no imports runs in Node, Bun, Cloudflare Workers and browsers. No native addon,
no install step, no threads, no SIMD.

It is built for preparing images for a model, where the result is at most a few megapixels and the source may be a
12-megapixel phone photo. It never holds the source image whole when it can avoid it:

- PNG rows stream into an area filter that keeps one output row.
- JPEG decodes at a reduced size (DCT scaling, 1/8 to 8/8).
- The orientation is applied while the output is written, so there is no transposed copy.

A 4000x3000 JPEG fits into 2000x2000 and encodes in about 200 ms with an 18 MiB peak. When the job is dropped, its
memory goes with it.

## Usage

```ts
import { readFile } from "node:fs/promises";
import { compileImages, openImageJob } from "@earendil-works/pi-images";

const module = await compileImages(await readFile(new URL(import.meta.resolve("@earendil-works/pi-images/pi-images.wasm"))));

const job = await openImageJob(module);
const fitted = job.fit(bytes, 2000, 2000, orientation); // { from: { width, height }, width, height } or undefined
if (fitted !== undefined) {
	const jpeg = job.jpeg(80)!.slice(); // a view into the job's memory: copy it before the next call
}
job.close();
```

`orientation` is the EXIF orientation, 1 to 8; any other value is taken as upright. The library does not read EXIF;
the caller passes it.

The API:

- **`compileImages(bytes)`** compiles `pi-images.wasm`. Cloudflare Workers cannot compile at runtime. There, import
  the file instead: Wrangler's default rule turns `import wasm from "@earendil-works/pi-images/pi-images.wasm"` into a
  compiled `WebAssembly.Module`. Browsers can use `WebAssembly.compileStreaming(fetch(url))`.
- **`openImageJob(module)`** creates a fresh instance with its own memory. It is asynchronous because browsers refuse
  to instantiate modules over 4 KB synchronously on their main thread.
- **`job.check(bytes)`** decodes everything and keeps nothing. It returns the size as stored, or `undefined` when the
  bytes do not decode. Use it to validate an image you will pass on unchanged.
- **`job.fit(bytes, maxWidth, maxHeight, orientation)`** decodes into the largest size within the limits once the
  image is upright, never larger, at least 1x1. It keeps the result for `shrink` and the encoders, and returns the
  upright sizes before (`from`) and after.
- **`job.shrink({ width, height })`** scales the kept image down with the same filter.
- **`job.png()`** and **`job.jpeg(quality)`** return the encoding as a view into the job's memory, valid until the
  next call on the job.
  - They return `undefined` when the image cannot be encoded. JPEG's sides end at 65,535 pixels.
  - PNG is RGB or RGBA (RGB when every pixel is opaque), with adaptive filtering and DEFLATE level 1.
  - JPEG is 4:2:0 baseline; alpha is ignored.
- **`job.memoryBytes`** is the job's memory. It only grows, so it is the job's peak.
- **`job.close()`** drops the instance.

The format comes from the bytes, not from a declared type: PNG (8 and 16 bits, gray, palette, transparency,
interlaced, the default image of an APNG), JPEG (baseline, progressive, gray, CMYK, and lossless at 2 to 16 bits), GIF
(the first frame on its logical screen), WebP (lossy, lossless, alpha, the first frame of an animation) and BMP. A file
cut short, damaged, or without pixels is refused (`undefined`).

## Memory

A WebAssembly instance's memory never shrinks while the instance lives; the only way to free it is to drop the
instance. A job is one instance. Keep a job for a burst of images, then drop it; its memory goes at the engine's next
garbage collection. Each `check` and `fit` frees the previous image and encoding before it takes the next input, so a
job settles at its largest image's peak: twelve large images in a row (JPEG, progressive JPEG, photo and screenshot
PNG, twice over) stayed within 0.2 MiB of the largest one's peak alone (`test/index.test.ts` holds it to 1 MiB).

Peaks when fitting into 2000x2000 and encoding as JPEG and PNG (`test/index.test.ts`):

| image | peak |
| --- | --- |
| 4000x3000 JPEG | 18 MiB |
| 4000x3000 progressive JPEG (it keeps every DCT coefficient while it decodes) | 52 MiB |
| 3000x2000 PNG | 16 MiB |
| 4000x3000 lossless WebP without alpha (decoded whole, through an RGBA scratch buffer) | 92 MiB |
| 8192x8192 interlaced PNG (decoded whole) | 207 MiB |

The module's memory is capped at 512 MiB, which `.cargo/config.toml` sets at link time. An 8192x8192 image decoded
whole fits under it. Anything that needs more traps instead of growing the process toward wasm32's 4 GiB, so a
decompression bomb (`fixtures/gif-bomb.gif`, a 61-byte GIF with a 16000x16000 screen) fails its job. A trap (out of
memory, a panic) closes the job and rethrows; the next job is unaffected.

## Building and testing

The Rust toolchain is pinned in `rust-toolchain.toml` (rustup installs it), and every build is `--locked`. A C
compiler is needed for the fixture generator (`libwebp`, for lossy WebP fixtures).

```bash
npm ci --ignore-scripts
npm run fixtures                    # fixtures/ (committed, deterministic) and fixtures/large/
npm run build                       # pi-images.wasm and dist/
npm run check                       # biome, TypeScript, rustfmt, clippy
cargo test --locked --workspace     # the Rust unit tests
npm test                            # Node: every fixture, orientations, refusals, traps, peaks, parity with Photon
npm run test:workerd                # workerd via Miniflare: the same outputs as Node
CHROMIUM_BIN=/path/to/chrome npm run test:browser   # a browser's main thread: the same outputs as Node
npm run bench                       # time, peak memory and output size against Photon
```

`scripts/ci.sh <job>` is what CI runs (`.github/workflows/ci.yml`), so a local run matches it. The fixtures are
synthetic, made by `fixtures/generate`, so the repository carries no third-party images. `test/digests.json` holds what
every case of `test/outputs.js` must give, on every Node version, in workerd and in a browser; `npm run digests`
rewrites it when the output changes on purpose. `THIRD-PARTY.md` is written by `npm run notices` from `Cargo.lock`, and
CI fails when it is stale or a crate's notice is missing.

## Releasing

Releases are published to npm by `.github/workflows/release.yml`, using trusted publishing: npm accepts the
workflow's OIDC token, so there is no npm token, and npm attaches a provenance attestation.

**To release:**

1. Bump `version` in `package.json` and commit.
2. Tag the commit `v<version>` and push the tag.
3. The `verify` job builds with the pinned toolchain, runs every test, and packs the tarball.
4. The `publish` job, in the protected `npm-publish` environment, publishes exactly that tarball: a dry run first,
   then for real.

**Set up once by an admin of the earendil-works npm organization and GitHub organization** (npm's rules as of
2026-11-30, from [npm's trusted publishing docs](https://docs.npmjs.com/trusted-publishers) and
[`npm trust`](https://docs.npmjs.com/cli/v11/commands/npm-trust)):

1. **The first version is published by hand.** A trusted publisher is configured in a package's settings, and
   `npm trust` says the package must already exist on the registry. So someone with publish rights on
   `@earendil-works` and 2FA publishes once from a checkout of the tagged commit:
   `npm ci --ignore-scripts && npm run build && npm publish --access public`.
   - If every published version should carry provenance, make that first publish a placeholder instead (for example
     `0.0.0` with only the README), then deprecate it, and let the workflow publish `0.1.0`.
2. **Add the trusted publisher** on npmjs.com, under the package's Settings, then Trusted Publisher, then GitHub
   Actions:
   - organization `earendil-works`;
   - repository `pi-images`;
   - workflow `release.yml`;
   - environment `npm-publish`.
   - Under allowed actions, allow `npm publish`. Configurations created after 2026-09-03 allow only `npm stage publish`
     by default, and the workflow publishes directly.
   - The new configuration must complete a successful publish within 2 days, or it expires and has to be deleted and
     created again. So tag a release soon after adding it.
3. **Restrict tokens:** under Publishing access, choose "Require two-factor authentication and disallow tokens", as
   npm recommends.
4. **Create the GitHub environment** `npm-publish` in the repository's settings, with required reviewers if releases
   should wait for an approval.

Trusted publishing needs npm 11.5.1 or later and Node 22.14 or later. The workflow installs npm 11.16.0 on Node 24.

## Licence

MIT. `pi-images.wasm` includes the Rust crates listed in [THIRD-PARTY.md](THIRD-PARTY.md), with their notices, which
the package ships. This software is based in part on the work of the Independent JPEG Group.
