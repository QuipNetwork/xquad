// Copyright (C) 2026 Postquant Labs Incorporated
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Tests for scripts/docs-portal-preload.mjs, and for what
// scripts/docs-portal.mjs makes of a build: whether the portal converted
// this book, what a failure on a branch that lacks the last release says,
// and how a preview stops. Run by `make check-docs-portal`.
//
// Both scripts find their repository from their own path, so each test run
// copies them into a throwaway one. The tests stand in for gitlab.com by
// replacing `fetch` before importing the preload.

import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { after, test } from "node:test";
import { pathToFileURL } from "node:url";

const API = "https://gitlab.com/api/v4/projects/80173065";
const root = mkdtempSync(path.join(tmpdir(), "xquad-preload-test-"));
after(() => rmSync(root, { recursive: true, force: true }));

const git = (...args) => execFileSync("git", ["-c", "user.name=test", "-c", "user.email=test@example.invalid", ...args], { cwd: root, encoding: "utf8" });
const write = (file, text) => {
    mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
    writeFileSync(path.join(root, file), text);
};

// v0.7.1 is released, the tree is on its way to 0.8.0, and since then one
// page left the book for spec/ and another much like it was written, one was
// renamed with a plain `mv`, one deleted and one added.
const page = (name) => `# ${name}\n\n${`Text of the ${name} page.\n`.repeat(20)}`;
write("xqvm/Cargo.toml", '[package]\nname = "xqvm"\nversion = "0.8.0-dev"\n');
write(".gitignore", "docs/book/build/\n");
for (const name of ["SUMMARY", "old", "gone", "left"]) write(`docs/book/src/${name}.md`, page(name));
git("init", "--quiet");
git("add", "--all");
git("commit", "--quiet", "--no-verify", "--no-gpg-sign", "-m", "test");
git("-c", "tag.gpgSign=false", "tag", "v0.7.1");
mkdirSync(path.join(root, "spec"));
git("mv", "docs/book/src/left.md", "spec/left.md");
git("commit", "--quiet", "--no-verify", "--no-gpg-sign", "-m", "test");
write("docs/book/src/similar.md", `${page("left")}Then a line of its own.\n`);
renameSync(path.join(root, "docs/book/src/old.md"), path.join(root, "docs/book/src/new.md"));
rmSync(path.join(root, "docs/book/src/gone.md"));
write("docs/book/src/added.md", "# Added\n\nNothing like the others.\n");
write("docs/book/build/page.md", "built\n");

const asked = [];
let commit = "c1";
const unchanged = () => Response.json({ compare_timeout: false, diffs: [] });
let reply = unchanged; // to everything but the tag list
globalThis.fetch = async (input) => {
    asked.push(String(input));
    if (!String(input).includes("/repository/tags")) return reply();
    const names = ["v0.9.0", "v0.8.0", "v0.8.0-rc1", "v0.7.1", "v0.7.0"];
    return Response.json(names.map((name) => ({ name, commit: { id: `${name}-${commit}` } })), { headers: { "x-next-page": "2" } });
};
mkdirSync(path.join(root, "scripts"));
for (const script of ["docs-portal-preload.mjs", "docs-portal.mjs"]) {
    copyFileSync(path.join(import.meta.dirname, "..", script), path.join(root, "scripts", script));
}
process.env.XQUAD_PORTAL_CACHE = path.join(root, "cache");
await import(pathToFileURL(path.join(root, "scripts/docs-portal-preload.mjs")).href);

const json = async (endpoint) => (await fetch(`${API}${endpoint}`)).json();
const raw = (file, ref) => `${API}/repository/files/${encodeURIComponent(file)}/raw?ref=${ref}`;

test("the stand-in is the newest release, listed once", async () => {
    const first = await fetch(`${API}/repository/tags?order_by=version&page=1`);
    assert.deepEqual((await first.json()).map((tag) => tag.name), ["v0.8.0", "v0.8.0-rc1", "v0.7.1", "v0.7.0"]);
    assert.equal(first.headers.get("x-next-page"), "2");
    const second = await json("/repository/tags?order_by=version&page=2");
    assert.deepEqual(second.map((tag) => tag.name), ["v0.8.0-rc1", "v0.7.1", "v0.7.0"]);
});

test("the stand-in's docs:build passed", async () => {
    const [pipeline] = await json("/pipelines?ref=v0.8.0&scope=tags&per_page=100");
    const jobs = await json(`/pipelines/${pipeline.id}/jobs?scope[]=success&per_page=100`);
    assert.deepEqual(jobs.map((job) => job.name), ["docs:build"]);
});

test("the stand-in's files are the ones on disk", async () => {
    const tree = await json("/repository/tree?path=docs/book&ref=v0.8.0&recursive=true&per_page=100&page=1");
    assert.deepEqual(
        tree.map((entry) => entry.path).sort(),
        ["docs/book/src/SUMMARY.md", "docs/book/src/added.md", "docs/book/src/new.md", "docs/book/src/similar.md"],
    );
    assert.equal(await (await fetch(raw("docs/book/src/new.md", "v0.8.0"))).text(), page("old"));
});

test("a page moved with a plain mv is a rename, and the index is untouched", async () => {
    const before = git("status", "--porcelain");
    const { compare_timeout, diffs } = await json("/repository/compare?from=v0.7.1&to=v0.8.0&straight=true");
    assert.equal(compare_timeout, false);
    assert.deepEqual(diffs, [
        { renamed_file: false, old_path: "docs/book/src/added.md", new_path: "docs/book/src/added.md" },
        { renamed_file: false, old_path: "docs/book/src/gone.md", new_path: "docs/book/src/gone.md" },
        { renamed_file: true, old_path: "docs/book/src/old.md", new_path: "docs/book/src/new.md" },
        // Compared within the book alone, this would be where left.md went.
        { renamed_file: false, old_path: "docs/book/src/similar.md", new_path: "docs/book/src/similar.md" },
        { renamed_file: true, old_path: "docs/book/src/left.md", new_path: "spec/left.md" },
    ]);
    assert.equal(git("status", "--porcelain"), before);
});

test("a release tag missing from the clone is named", async () => {
    await assert.rejects(json("/repository/compare?from=v0.7.0&to=v0.8.0"), /no release tag v0\.7\.0.*git fetch --tags/);
});

test("an unknown request about the stand-in fails without asking GitLab", async () => {
    asked.length = 0;
    for (const endpoint of ["/repository/commits/v0.8.0", "/repository/archive?sha=v0.8.0", "/pipelines/0", "/repository/compare?from=v0.8.0&to=v0.9.0"]) {
        await assert.rejects(json(endpoint), (error) => /no answer for this request/.test(error.message) && error.retryable === false);
    }
    await assert.rejects(fetch(raw("xqvm/Cargo.toml", "v0.8.0")), /no answer for this request/);
    assert.deepEqual(asked, []);
});

test("answers about real releases are cached until the tag moves", async () => {
    const urls = [raw("docs/book/src/SUMMARY.md", "v0.7.0"), `${API}/repository/compare?from=v0.7.0&to=v0.7.1&straight=true`];
    const askTwice = async () => {
        await fetch(`${API}/repository/tags?page=1`);
        asked.length = 0;
        for (const url of [...urls, ...urls]) assert.deepEqual(await (await fetch(url)).json(), { compare_timeout: false, diffs: [] });
        return [...asked];
    };
    assert.deepEqual(await askTwice(), urls);
    commit = "c2";
    assert.deepEqual(await askTwice(), urls);
});

test("a compare GitLab gave up on and an error are not cached", async () => {
    await fetch(`${API}/repository/tags?page=1`);
    for (const [url, failure] of [
        [`${API}/repository/compare?from=v0.7.0&to=v0.7.1`, () => Response.json({ compare_timeout: true, diffs: [] })],
        [raw("docs/book/src/new.md", "v0.7.0"), () => new Response("down", { status: 503 })],
    ]) {
        reply = failure;
        await fetch(url);
        reply = unchanged;
        assert.deepEqual(await (await fetch(url)).json(), { compare_timeout: false, diffs: [] });
    }
});

const SUMMARY = "docs/book/src/SUMMARY.md";

// A portal with nothing to it but a build that asks for `reads` at the
// stand-in, under a script name the preload does not know, and then runs
// `build`. `smoke` is the script of its smoke check, `dev` of its dev
// server. Returns the environment to run the driver on it with.
let portals = 0;
function portalEnv({ reads, build = "", smoke = "", dev = "" }) {
    const portal = `portal-${++portals}`;
    const scripts = { build: "node scripts/sync-book.mjs", start: 'node -e "setInterval(() => {}, 1000)"', dev: "node scripts/dev.mjs" };
    write(`${portal}/package.json`, JSON.stringify({ name: "portal", scripts }));
    mkdirSync(path.join(root, portal, "node_modules"));
    for (const name of ["sync-xquad", "check-xquad-urls", "check-diagrams"]) write(`${portal}/scripts/${name}.mjs`, "");
    write(`${portal}/scripts/smoke.mjs`, smoke);
    write(`${portal}/scripts/dev.mjs`, dev);
    write(`${portal}/scripts/sync-book.mjs`, `await fetch(${JSON.stringify(raw(reads, "v0.8.0"))});\n${build}\n`);
    const { NODE_OPTIONS, NODE_TEST_CONTEXT, ...env } = process.env;
    return { ...env, TMPDIR: root, PORTAL_DIR: path.join(root, portal), XDG_CACHE_HOME: path.join(root, "xdg") };
}

function check(portal) {
    // The driver takes over the shell's process id, which its marker file is
    // named after, so every run starts with one left over from an earlier.
    return spawnSync("sh", ["-c", ': > "$TMPDIR/xquad-docs-served-$$"; exec node scripts/docs-portal.mjs check'], {
        cwd: root,
        encoding: "utf8",
        env: portalEnv(portal),
    });
}

test("the check passes only if the portal read this book", () => {
    const read = check({ reads: SUMMARY });
    assert.equal(read.status, 0, read.stderr);
    const other = check({ reads: "docs/book/src/new.md" });
    assert.equal(other.status, 1);
    assert.match(other.stderr, /converted some other book/);
});

test("a failed build and a failed portal check fail the check", () => {
    const build = check({ reads: SUMMARY, build: "process.exit(3);" });
    assert.equal(build.status, 1);
    assert.match(build.stderr, /could not build the book/);
    assert.doesNotMatch(build.stderr, /does not contain/);
    const smoke = check({ reads: SUMMARY, smoke: "process.exit(3);" });
    assert.equal(smoke.status, 1);
    assert.match(smoke.stderr, /failed: smoke\.mjs/);
});

test("a failed build names the last earlier release this branch does not contain", () => {
    const released = git("commit-tree", "HEAD^{tree}", "-m", "test").trim();
    const tags = ["v0.7.2", "v0.7.3-rc1", "v0.8.0", "v0.10.0"];
    for (const tag of tags) git("-c", "tag.gpgSign=false", "tag", tag, released);
    const failed = check({ reads: SUMMARY, build: "process.exit(3);" });
    writeFileSync(path.join(root, ".git/shallow"), git("rev-parse", "HEAD"));
    const shallow = check({ reads: SUMMARY, build: "process.exit(3);" });
    rmSync(path.join(root, ".git/shallow"));
    git("tag", "--delete", ...tags);
    assert.equal(failed.status, 1);
    assert.match(failed.stderr, /does not contain v0\.7\.2\..*back-merge main into dev/);
    assert.equal(shallow.status, 1);
    assert.doesNotMatch(shallow.stderr, /does not contain/);
});

test("a stopped preview kills its dev server without asking it", async () => {
    const asked = path.join(root, "asked-to-stop");
    const dev = `import { writeFileSync } from "node:fs";
        process.on("SIGTERM", () => { writeFileSync(${JSON.stringify(asked)}, ""); process.exit(); });
        setInterval(() => {}, 1000);
        console.log("dev server up", process.pid);`;
    const preview = spawn(process.execPath, ["scripts/docs-portal.mjs", "preview"], {
        cwd: root,
        env: portalEnv({ reads: SUMMARY, dev }),
        stdio: ["ignore", "pipe", "ignore"],
    });
    const closed = new Promise((resolve) => preview.on("close", resolve));
    let server;
    for await (const chunk of preview.stdout.setEncoding("utf8")) {
        server ??= chunk.match(/dev server up (\d+)/)?.[1];
        if (server) preview.kill("SIGINT");
    }
    assert.equal(await closed, 130);
    assert.throws(() => process.kill(Number(server), 0), { code: "ESRCH" });
    assert.equal(existsSync(asked), false);
});

test("other hosts and other projects are none of its business", async () => {
    asked.length = 0;
    const urls = ["https://example.com/v0.8.0", "https://gitlab.com/api/v4/projects/1/repository/commits/v0.8.0"];
    for (const url of urls) await fetch(url);
    assert.deepEqual(asked, urls);
});
