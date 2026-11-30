#!/usr/bin/env bash
# The CI jobs, one per argument; `.github/workflows/ci.yml` and `release.yml` run them, and a local run is the same.
#   rust      formatting, lints, Rust tests
#   build     fixtures regenerated (the committed ones must not change), the package built, THIRD-PARTY.md current
#             and shipped, the TypeScript checked
#   node      the Node tests (on whichever Node is first on PATH)
#   workerd   the workerd tests (Miniflare)
#   browser   the Chromium test (CHROMIUM_BIN)
# `node`, `workerd` and `browser` need what `build` made: dist/, pi-images.wasm, fixtures/large/.
set -euo pipefail
cd "$(dirname "$0")/.."

case "${1:-}" in
	rust)
		rustup toolchain install
		cargo fmt --all --check
		cargo clippy --locked --all-targets --workspace -- -D warnings
		cargo test --locked --workspace
		;;
	build)
		rustup toolchain install
		npm ci --ignore-scripts
		cargo run --locked --release -p generate -- fixtures
		git diff --exit-code -- fixtures
		npm run build
		node scripts/notices.ts --check
		npx biome ci --error-on-warnings
		npx tsc --noEmit -p tsconfig.check.json
		;;
	node)
		npm ci --ignore-scripts
		node --version
		npm test
		;;
	workerd)
		npm ci --ignore-scripts
		npm run test:workerd
		;;
	browser)
		npm ci --ignore-scripts
		npm run test:browser
		;;
	*)
		echo "usage: scripts/ci.sh rust|build|node|workerd|browser" >&2
		exit 2
		;;
esac
