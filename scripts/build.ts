// Builds the package: the WebAssembly with the pinned toolchain (`rust-toolchain.toml`, `--locked`), copied to
// `pi-images.wasm`, its size printed, then the TypeScript wrapper into `dist/`. Run: npm run build

import { execFileSync } from "node:child_process";
import { copyFileSync, statSync } from "node:fs";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const run = (command: string, args: string[]): void => {
	execFileSync(command, args, { cwd: root, stdio: "inherit" });
};

run("cargo", ["build", "--locked", "--release", "--target", "wasm32-unknown-unknown", "-p", "pi-images"]);
copyFileSync(`${root}target/wasm32-unknown-unknown/release/pi_images.wasm`, `${root}pi-images.wasm`);
console.log(`pi-images.wasm: ${statSync(`${root}pi-images.wasm`).size} bytes`);
run(process.execPath, [`${root}node_modules/typescript/bin/tsc`, "-p", "tsconfig.json"]);
