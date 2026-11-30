// The library in a headless Chromium's main thread (`CHROMIUM_BIN`; on the build machine `chromium-docker`), driven
// over the DevTools protocol: `page.html` fetches and compiles the wasm and fits every case of `outputs.js`, which
// must equal Node's. Run: npm run build && CHROMIUM_BIN=... npm run test:browser

import assert from "node:assert/strict";
import { type ChildProcess, spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { after, before, it } from "node:test";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { cases, fitDigest } from "../outputs.js";
import { bytesOf, fixtures, job } from "../support.ts";

const CHROMIUM = process.env.CHROMIUM_BIN;
if (CHROMIUM === undefined) throw new Error("The browser test needs CHROMIUM_BIN, a Chromium or Chrome binary");

const ROOT = fileURLToPath(new URL("../..", import.meta.url));
/** What the page may load. */
const SERVED = ["dist/", "test/", "fixtures/", "pi-images.wasm"];
const TYPES: Record<string, string> = {
	".html": "text/html",
	".js": "text/javascript",
	".json": "application/json",
	".wasm": "application/wasm",
};
/** How long the page and every DevTools call may take before the test fails instead of waiting. */
const DEADLINE_MS = 60_000;

let server: Server;
let chromium: ChildProcess;
let profile: string;

before(async () => {
	server = createServer((request, response) => {
		const path = normalize(decodeURIComponent(new URL(request.url ?? "/", "http://page").pathname)).slice(1);
		if (!SERVED.some((prefix) => path.startsWith(prefix))) {
			response.writeHead(404).end();
			return;
		}
		try {
			const body = readFileSync(join(ROOT, path));
			response.writeHead(200, { "content-type": TYPES[extname(path)] ?? "application/octet-stream" }).end(body);
		} catch {
			response.writeHead(404).end();
		}
	});
	await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
	profile = mkdtempSync(join(tmpdir(), "pi-images-browser-"));
	chromium = spawn(
		CHROMIUM,
		[
			"--headless=new",
			"--no-sandbox",
			"--disable-gpu",
			"--disable-dev-shm-usage",
			"--remote-debugging-address=127.0.0.1",
			"--remote-debugging-port=0",
			`--user-data-dir=${profile}`,
			"about:blank",
		],
		{ stdio: "ignore" },
	);
});

after(async () => {
	// SIGTERM reaches Chromium also through a wrapper that runs it in a container (`docker run` passes it on); a
	// SIGKILL would end only the wrapper. The test closes the browser first; this ends one it could not reach.
	if (chromium.exitCode === null && chromium.signalCode === null) {
		const exited = new Promise((resolve) => chromium.once("exit", resolve));
		chromium.kill("SIGTERM");
		await Promise.race([exited, sleep(10_000)]);
		chromium.kill("SIGKILL");
	}
	server.close();
	rmSync(profile, { recursive: true, force: true });
});

/** The browser's DevTools endpoint, once Chromium wrote it (the port, then the path, in two steps). */
async function endpoint(): Promise<string> {
	const deadline = Date.now() + DEADLINE_MS;
	while (Date.now() < deadline) {
		try {
			const [port, path] = readFileSync(join(profile, "DevToolsActivePort"), "utf8").split("\n");
			if (path) return `ws://127.0.0.1:${port}${path}`;
		} catch {
			// Not written yet.
		}
		await sleep(50);
	}
	throw new Error("Chromium did not start");
}

/**
 * A DevTools connection: `call` sends a command (to a page's session when given) and waits for its answer; `event`
 * waits for the next event of a kind in a session.
 */
async function connect(url: string) {
	const socket = new WebSocket(url);
	await new Promise((resolve, reject) => {
		socket.addEventListener("open", resolve, { once: true });
		socket.addEventListener("error", reject, { once: true });
	});
	const pending = new Map<number, { resolve(value: unknown): void; reject(error: Error): void }>();
	const listeners = new Map<string, () => void>();
	socket.addEventListener("message", (event) => {
		const message = JSON.parse(String(event.data)) as {
			id?: number;
			result?: unknown;
			error?: { message: string };
			method?: string;
			sessionId?: string;
		};
		if (message.method !== undefined) listeners.get(`${message.sessionId}/${message.method}`)?.();
		const waiting = message.id === undefined ? undefined : pending.get(message.id);
		if (waiting === undefined) return;
		pending.delete(message.id!);
		if (message.error) waiting.reject(new Error(message.error.message));
		else waiting.resolve(message.result);
	});
	let next = 0;
	const call = (method: string, params: object, sessionId?: string): Promise<unknown> => {
		const id = ++next;
		socket.send(JSON.stringify({ id, method, params, ...(sessionId === undefined ? {} : { sessionId }) }));
		return new Promise((resolve, reject) => {
			const timer = setTimeout(() => reject(new Error(`${method}: no answer`)), DEADLINE_MS);
			pending.set(id, {
				resolve: (value) => {
					clearTimeout(timer);
					resolve(value);
				},
				reject: (error) => {
					clearTimeout(timer);
					reject(error);
				},
			});
		});
	};
	const event = (method: string, sessionId: string): Promise<void> =>
		new Promise((resolve, reject) => {
			const timer = setTimeout(() => reject(new Error(`${method}: never came`)), DEADLINE_MS);
			listeners.set(`${sessionId}/${method}`, () => {
				clearTimeout(timer);
				listeners.delete(`${sessionId}/${method}`);
				resolve();
			});
		});
	return { call, event, close: () => socket.close() };
}

it("gives Node's outputs for every case, in Chromium's main thread", async () => {
	const devtools = await connect(await endpoint());
	try {
		const port = (server.address() as AddressInfo).port;
		const { targetId } = (await devtools.call("Target.createTarget", { url: "about:blank" })) as { targetId: string };
		const { sessionId } = (await devtools.call("Target.attachToTarget", { targetId, flatten: true })) as {
			sessionId: string;
		};
		await devtools.call("Page.enable", {}, sessionId);
		// Evaluated only once the page loaded: an evaluation in the blank page's context would die with it.
		const loaded = devtools.event("Page.loadEventFired", sessionId);
		await devtools.call("Page.navigate", { url: `http://127.0.0.1:${port}/test/browser/page.html` }, sessionId);
		await loaded;
		const expression = `new Promise((resolve) => { const ready = () => window.result ? resolve(window.result) : setTimeout(ready, 20); ready(); })`;
		const evaluated = (await devtools.call(
			"Runtime.evaluate",
			{ expression, awaitPromise: true, returnByValue: true },
			sessionId,
		)) as { result: { value: unknown }; exceptionDetails?: { text: string } };
		assert.equal(evaluated.exceptionDetails, undefined);
		const expected = [];
		for (const { file, max, orientation } of cases(fixtures)) {
			expected.push(await fitDigest(await job(), bytesOf(file), max, orientation));
		}
		assert.deepEqual(evaluated.result.value, expected);
	} finally {
		await devtools.call("Browser.close", {});
		devtools.close();
	}
});
