// Writes THIRD-PARTY.md: the licence notices of every crate compiled into pi-images.wasm, which their licences require
// in copies of the binary. The crates are `cargo tree`'s for the wasm target (normal dependencies, Cargo.lock's
// versions); for each, the licence chosen among those it offers (MIT, else BSD-3-Clause, else Zlib), plus any licence it
// adds with AND (jpeg-encoder's IJG), with the crate's own notice files, verbatim. A crate without a matching notice
// file fails the run. `--check` writes nothing: it fails when THIRD-PARTY.md differs from what this would write, or
// when `npm pack` would not ship it. Run: node scripts/notices.ts [--check]

import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = fileURLToPath(new URL("..", import.meta.url));
const OUTPUT = join(ROOT, "THIRD-PARTY.md");

/** The licences chosen, in order of preference, each with the words its notice files contain. */
const CHOICES: readonly { readonly id: string; readonly text: string }[] = [
	{ id: "MIT", text: "Permission is hereby granted, free of charge" },
	{ id: "BSD-3-Clause", text: "Redistribution and use in source and binary forms" },
	{ id: "Zlib", text: "This software is provided 'as-is'" },
];

/** Licences a crate adds with AND, each with the words its notice contains. */
const ADDED: readonly { readonly id: string; readonly text: string }[] = [
	{ id: "IJG", text: "Independent JPEG Group" },
];

type Crate = { readonly name: string; readonly version: string; readonly license: string; readonly directory: string };
type Notice = { readonly crate: Crate; readonly used: string; readonly files: readonly string[] };

const notices = crates().map(notice);
const written = render(notices);
if (process.argv.includes("--check")) {
	if (readFileSync(OUTPUT, "utf8") !== written) fail("THIRD-PARTY.md is stale: run node scripts/notices.ts");
	const packed = JSON.parse(execFileSync("npm", ["pack", "--dry-run", "--json"], { cwd: ROOT, encoding: "utf8" })) as {
		files: { path: string }[];
	}[];
	for (const file of ["THIRD-PARTY.md", "LICENSE", "pi-images.wasm"]) {
		if (!packed[0]!.files.some(({ path }) => path === file)) fail(`npm pack would not ship ${file}`);
	}
	console.log(`THIRD-PARTY.md is current: ${notices.length} crates, and the package ships it`);
} else {
	writeFileSync(OUTPUT, written);
	console.log(`THIRD-PARTY.md: ${notices.length} crates`);
}

function fail(message: string): never {
	console.error(message);
	process.exit(1);
}

/** The crates compiled into the wasm, but this one. */
function crates(): Crate[] {
	const cargo = (args: string[]) => execFileSync("cargo", ["--locked", ...args], { cwd: ROOT, encoding: "utf8" });
	const tree = cargo([
		"tree",
		"-p",
		"pi-images",
		"--target",
		"wasm32-unknown-unknown",
		"-e",
		"normal",
		"--prefix",
		"none",
		"--format",
		"{p}",
	]);
	const used = new Set(
		tree
			.split("\n")
			.map((line) => line.split(" ").slice(0, 2).join(" ").trim())
			.filter(Boolean),
	);
	const metadata = JSON.parse(cargo(["metadata", "--format-version", "1"])) as {
		packages: { name: string; version: string; license: string | null; manifest_path: string }[];
	};
	return metadata.packages
		.filter((each) => each.name !== "pi-images" && used.has(`${each.name} v${each.version}`))
		.map((each) => ({
			name: each.name,
			version: each.version,
			license: each.license ?? fail(`${each.name} ${each.version} declares no licence`),
			directory: dirname(each.manifest_path),
		}))
		.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
}

/** The licence chosen for `crate`, and its notice files with the AND-added ones. */
function notice(crate: Crate): Notice {
	const chosen = CHOICES.find((choice) => new RegExp(`\\b${choice.id}\\b`).test(crate.license));
	if (chosen === undefined)
		fail(`${crate.name} ${crate.version}: none of ${CHOICES.map(({ id }) => id)} in ${crate.license}`);
	const candidates = readdirSync(crate.directory)
		.filter((name) => /^(licen[cs]e|copying|notice)/i.test(name))
		.sort();
	const containing = (text: string) =>
		candidates.filter((name) => readFileSync(join(crate.directory, name), "utf8").includes(text));
	const files = containing(chosen.text);
	if (files.length === 0)
		fail(`${crate.name} ${crate.version}: no ${chosen.id} notice among ${candidates.join(", ")}`);
	const added = ADDED.filter(({ id }) => new RegExp(`AND\\s+${id}\\b`).test(crate.license));
	for (const each of added) {
		const found = containing(each.text);
		if (found.length === 0)
			fail(`${crate.name} ${crate.version}: no ${each.id} notice among ${candidates.join(", ")}`);
		files.push(...found.filter((name) => !files.includes(name)));
	}
	return { crate, used: [chosen.id, ...added.map(({ id }) => id)].join(" AND "), files };
}

function render(notices: readonly Notice[]): string {
	const rows = notices.map(({ crate, used }) => `| ${crate.name} | ${crate.version} | ${crate.license} | ${used} |`);
	const sections = notices.map(({ crate, files }) =>
		[
			`## ${crate.name} ${crate.version}`,
			"",
			...files.flatMap((name) => [
				`\`${name}\`:`,
				"",
				"```text",
				readFileSync(join(crate.directory, name), "utf8").trimEnd(),
				"```",
				"",
			]),
		].join("\n"),
	);
	return `${[
		"# Third-party notices",
		"",
		"<!-- Written by scripts/notices.ts from Cargo.lock; CI fails when it is stale. -->",
		"",
		"`pi-images.wasm` is compiled from this repository's Rust code and the crates below. Each is used under the",
		"licence in the last column, chosen among those it offers; its notice follows, as the crate ships it.",
		"",
		"This software is based in part on the work of the Independent JPEG Group (jpeg-encoder's forward DCT, ported",
		"from mozjpeg).",
		"",
		"| crate | version | offered | used under |",
		"| --- | --- | --- | --- |",
		...rows,
		"",
		...sections,
	]
		.join("\n")
		.trimEnd()}\n`;
}
