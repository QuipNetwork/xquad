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
// Runs the book in this working tree through the developer portal's build.
// Tests for scripts/docs-portal-preload.mjs, run by `make check-docs-portal`.
//
// The preload finds its repository from its own path, so each test run
// copies it into a throwaway one, and stands in for gitlab.com by replacing
// `fetch` before importing it.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from "node:fs";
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
// page was renamed with a plain `mv`, one deleted and one added.
const page = (name) => `# ${name}\n\n${`Text of the ${name} page.\n`.repeat(20)}`;
write("xqvm/Cargo.toml", '[package]\nname = "xqvm"\nversion = "0.8.0-dev"\n');
write(".gitignore", "docs/book/build/\n");
for (const name of ["SUMMARY", "old", "gone"]) write(`docs/book/src/${name}.md`, page(name));
git("init", "--quiet");
git("add", "--all");
git("commit", "--quiet", "--no-verify", "--no-gpg-sign", "-m", "test");
git("-c", "tag.gpgSign=false", "tag", "v0.7.1");
renameSync(path.join(root, "docs/book/src/old.md"), path.join(root, "docs/book/src/new.md"));
rmSync(path.join(root, "docs/book/src/gone.md"));
write("docs/book/src/added.md", "# Added\n\nNothing like the others.\n");
write("docs/book/build/page.md", "built\n");

const asked = [];
let commit = "c1";
globalThis.fetch = async (input) => {
    asked.push(String(input));
    if (!String(input).includes("/repository/tags")) return Response.json({ compare_timeout: false, diffs: [] });
    const names = ["v0.9.0", "v0.8.0", "v0.8.0-rc1", "v0.7.1", "v0.7.0"];
    return Response.json(names.map((name) => ({ name, commit: { id: `${name}-${commit}` } })), { headers: { "x-next-page": "2" } });
};
mkdirSync(path.join(root, "scripts"));
copyFileSync(path.join(import.meta.dirname, "../docs-portal-preload.mjs"), path.join(root, "scripts/docs-portal-preload.mjs"));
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
        ["docs/book/src/SUMMARY.md", "docs/book/src/added.md", "docs/book/src/new.md"],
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

test("other hosts and other projects are none of its business", async () => {
    asked.length = 0;
    const urls = ["https://example.com/v0.8.0", "https://gitlab.com/api/v4/projects/1/repository/commits/v0.8.0"];
    for (const url of urls) await fetch(url);
    assert.deepEqual(asked, urls);
});
