import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";

await test("the embedded phone matches the tested sources and includes the publisher license", async (): Promise<void> => {
	const result = await build({
		entryPoints: [fileURLToPath(new URL("../src/demo.ts", import.meta.url))],
		bundle: true,
		format: "esm",
		target: "es2022",
		minify: true,
		legalComments: "eof",
		write: false,
	});
	const [bundle] = result.outputFiles;
	assert.ok(bundle);
	const server = await readFile(
		new URL("../../../crates/server/src/demo/phone.js", import.meta.url),
		"utf8",
	);
	assert.ok(
		bundle.text === server,
		"Rebuild the embedded phone with npm run demo.",
	);
	const license = await readFile(
		new URL("../node_modules/sip.js/LICENSE.md", import.meta.url),
		"utf8",
	);
	assert.ok(
		server.replace(/\s+/gu, " ").includes(license.replace(/\s+/gu, " ").trim()),
	);
});
